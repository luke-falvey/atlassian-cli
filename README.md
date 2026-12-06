# atlassian-cli

A read-only command line client for Atlassian **Data Center** products, written
in Rust with [clap](https://docs.rs/clap) and [reqwest](https://docs.rs/reqwest).

```
atlassian <product> <resource> <action> [args]
```

| Product      | Command      | REST API            |
|--------------|--------------|---------------------|
| Jira         | `jira`       | `/rest/api/2`       |
| Jira Software (Agile) | `agile` (alias `jira-software`) | `/rest/agile/1.0` |
| Confluence   | `confluence` | `/rest/api`         |
| Bitbucket    | `bitbucket`  | `/rest/api/latest`  |

This first version only **reads**. The HTTP client has no method other than
`GET`, and a test checks that no other method is ever sent.

## Install

Download a binary from the
[Releases page](https://github.com/luke-falvey/atlassian-cli/releases). There
are builds for `linux-amd64`, `linux-arm64`, `macos-amd64` (Intel) and
`macos-arm64` (Apple Silicon):

```sh
version=v0.3.0 platform=linux-amd64
base=https://github.com/luke-falvey/atlassian-cli/releases/download/$version
curl -fLO "$base/atlassian-$version-$platform.tar.gz"
curl -fLO "$base/atlassian-$version-$platform.tar.gz.sha256"
shasum -a 256 -c "atlassian-$version-$platform.tar.gz.sha256"
tar xzf "atlassian-$version-$platform.tar.gz"
sudo install "atlassian-$version-$platform/atlassian" /usr/local/bin/
```

The Linux binaries need glibc 2.35 or newer (e.g. Ubuntu 22.04+, Debian 12+).
The macOS binaries are not notarized, so remove the quarantine flag first with
`xattr -d com.apple.quarantine atlassian` if macOS blocks them.

Or build from source:

```sh
cargo install --path .
```

## Configuration

Server URLs and credentials live in `~/.atlassian.toml`, with one section per
product:

```toml
# Default Basic-auth credentials, used by every product without its own.
username = "alice"
password = "my-password"

[jira]          # also used by `agile` (Jira Software)
base_url = "https://jira.example.com"

[confluence]
base_url = "https://wiki.example.com/confluence"   # include any context path
username = "svc-confluence"                        # optional per-product override
password = "other-password"

[bitbucket]
base_url = "https://bitbucket.example.com"
ca_cert = "/etc/ssl/corp-ca.pem"                   # optional extra CA certificate
```

```sh
chmod 600 ~/.atlassian.toml
```

- **Sections:** each product reads its own section: `[jira]`, `[confluence]`
  or `[bitbucket]`. `agile` uses `[jira]`, because Jira serves the Jira
  Software API.
- **Authentication:** only HTTP Basic auth is supported. A section's
  `username`/`password` override the top-level ones.
- **Unknown keys:** a misspelled key is an error, not silently ignored.
- **Permissions:** the CLI warns if other users can read the file.
- **Certificates:** the OS trust store is used for TLS. `ca_cert` adds one
  more PEM certificate for that product.

Flags override the file for one run:

| Flag | Overrides |
|------|-----------|
| `--config <PATH>` | the file location (default `~/.atlassian.toml`) |
| `--base-url <URL>` | the section's `base_url` |
| `--ca-cert <PATH>` | the section's `ca_cert` |

### Limiting what the CLI can read (`scope`)

Give a product a `scope` table to limit it to the projects, spaces or
repositories a task needs. This matters most when an LLM agent drives the CLI.

```toml
[jira.scope]                       # also limits `agile`
projects = ["ABC", "OPS"]

[confluence.scope]
spaces = ["DEV"]

[bitbucket.scope]
repos = ["PROJ/api", "WEB/*"]      # PROJECT/repo, or PROJECT/* for all its repos
max_results = 500                  # optional: most items `--all` returns (default 1000)
allow_raw = true                   # optional: allow `raw` (default false)
```

- **Own list per product:** each product's table takes its own list:
  `projects`, `spaces` or `repos`.
- **Optional settings:** `max_results` and `allow_raw` can be set in any
  product's table and apply only to that product.
- **Products without a table** aren't restricted, so give a `scope` table to
  every product an agent will use.

For a product with a scope:

- **Direct reads are checked before anything is sent.** This covers issue
  keys, project keys, space keys and `PROJECT/repo` arguments.
- **Ids that don't show their project are looked up first:**
  - A Confluence page id: its space is fetched and checked.
  - A board: the projects it shows must all be allowed.
  - A sprint: checked through its board.
  - An epic id: its key is fetched and checked.
- **Lists are limited and filtered.**
  - `jira issue list` and `jira issue search` only query the allowed
    projects, and `confluence search` only the allowed spaces.
  - `confluence space list` only asks for the allowed spaces.
  - `agile board list` and `confluence content list` need an allowed
    `--project` or `--space`.
  - Any out-of-scope items in a response are dropped.
- **Commands that read across the whole instance are refused.** That means
  user and group lookups, Jira filters and dashboards, and `raw` (unless
  `allow_raw = true`).
- **An empty list blocks everything except metadata.** For example,
  `projects = []` allows only instance metadata. Numeric Jira issue ids are
  refused too; use the key.

Refused commands fail with `blocked by scope: ...` and send nothing.

This limits what the CLI will ask for. It doesn't replace server-side
permissions: for agents, also use an account that can only see the allowed
projects, and don't let the agent edit `~/.atlassian.toml` or pass `--config`.

### Request log (`[log]`)

Every request is appended as one JSON line to
`~/.local/state/atlassian/requests.log`. Each line records:
- time, product, URL with its query, HTTP status and item count
- for refused commands: the command line and the reason

Credentials are never logged.

```toml
[log]
path = "~/atlassian-requests.log"   # optional; `~/` is your home directory
enabled = true                      # set false to turn logging off
```

If the log can't be written, the command fails instead of running unlogged.

## Examples

```sh
atlassian jira myself
atlassian jira issue get ABC-123 --fields summary,status --expand changelog
atlassian jira issue list --project ABC --open --assignee me --all
atlassian jira issue search "login timeout" --project ABC --open
atlassian agile board sprints 42 --state active
atlassian confluence content list --space DEV --type page --limit 10
atlassian confluence content get 123456 --expand body.storage,version
atlassian confluence search "release checklist" --space DEV --type page
atlassian bitbucket pull-request list PROJ my-repo --state OPEN
atlassian bitbucket file content PROJ my-repo README.md --at refs/heads/main

# Any GET endpoint that has no command yet:
atlassian jira raw /rest/api/2/application-properties -q key=jira.title
```

Use `--help` at any level (`atlassian bitbucket --help`,
`atlassian jira issue --help`) to see the resources, actions and options.

### Text search

`jira issue search <TEXT>` and `confluence search <TEXT>` find issues and
content whose text matches. There is still no free-form JQL or CQL: the
CLI builds the query from the text and fixed filters, quoting every value.

- **Jira** searches the summary, description, comments and text fields
  (`--summary-only` for the summary), and takes every `jira issue list`
  filter (`--project`, `--assignee`, `--status`, `--open`, ...).
- **Confluence** searches titles, bodies and labels (`--title-only` for
  titles), filtered by `--space`, `--type` and `--updated-since`, sorted by
  `--order-by relevance` (default), `updated`, `created` or `title`.
- Words match separately, with stemming. For a phrase, put double quotes
  inside the argument: `'"exact phrase"'`. `*` and `?` are wildcards.

### Output

Responses are printed as pretty JSON, or compact JSON with `--compact`, so
they pipe into `jq`. Raw file content (`bitbucket file content`) is printed
as-is.

### Pagination

List commands take `--start` and `--limit`, mapped onto each product's own
parameters (`startAt`/`maxResults` or `start`/`limit`). `--all` follows every
page and prints the items as one JSON array.

## Commands

| Product | Resources |
|---------|-----------|
| `jira` | `server-info`, `myself`, `issue` (list, search, get, comments, worklogs, transitions, watchers, votes, remote-links), `project` (list, get, components, versions, statuses, roles), `user` (get, search), `group` (members, search), `field`, `issue-type`, `issue-link-type`, `priority`, `status`, `resolution`, `filter` (get, favourite), `dashboard`, `raw` |
| `agile` | `board` (list, get, configuration, sprints, issues, backlog, epics), `sprint` (get, issues), `epic` (get, issues), `raw` |
| `confluence` | `space` (list, get, content), `content` (list, get, children, descendants, attachments, comments, labels, history), `search`, `user` (current, get), `group` (list, members), `raw` |
| `bitbucket` | `application-properties`, `project`, `repo`, `branch` (list, default), `tag`, `commit` (list, get, changes), `pull-request` (list, get, activities, changes, commits), `file` (list, browse, content), `user`, `group`, `raw` |

## Using with Claude and other LLM agents

The repo ships an [Agent Skill](.claude/skills/atlassian-cli/SKILL.md) that
teaches an agent how to use `atlassian`:
- when to use it, and that it can only read
- config setup
- example tasks with their commands
- output shapes
- troubleshooting

[`reference.md`](.claude/skills/atlassian-cli/reference.md) lists every command
and option; it's generated from the code.

The skill deliberately says nothing about setup: the agent is told not to read
or change configuration, and to pass configuration errors back to you. Set up
`~/.atlassian.toml` yourself first (see [Configuration](#configuration)).

- **Claude Code** in this repo picks the skill up automatically.
- **Everywhere else:** copy the folder into your personal skills directory.

  ```sh
  cp -r .claude/skills/atlassian-cli ~/.claude/skills/
  ```
- **Other agents:** point them at `SKILL.md`, or let them read `--help`. Every
  command and argument has a description, and a test enforces it.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

If you change a command or option, regenerate the skill's command reference.
`cargo test` fails while it's out of date:

```sh
UPDATE_REFERENCE=1 cargo test --test reference
```

### Releasing

1. Bump `version` in `Cargo.toml` (and `Cargo.lock` with `cargo check`), and merge.
2. Create the tag, either way:
   - push it from git:

     ```sh
     git tag v0.1.0
     git push origin v0.1.0
     ```

   - or draft a release on github.com with a new `v0.1.0` tag on `main`, and
     publish it.

The `Release` workflow (`.github/workflows/release.yml`) then:
- checks the tag matches the `Cargo.toml` version
- runs the checks and tests
- builds all four binaries on native GitHub runners
- attaches the `.tar.gz` archives and their `.sha256` checksums to the tag's
  release. It creates the release if there isn't one, or adds to it if you
  made it on github.com.

To build and attach the binaries again for an existing tag, go to **Actions →
Release → Run workflow**, and enter the tag (e.g. `v0.1.0`). Files with the
same name are replaced.

Pull requests that change the workflow, `Cargo.toml` or `Cargo.lock` run the
same builds without publishing, as does a manual run with no tag.

### How the tests work

| Where | What |
|-------|------|
| `src/**` unit tests | Credentials parsing, URL and query building for every command, pagination logic, error messages. |
| `tests/mock_harness.rs` | Tests the OpenAPI mock server itself against small fixture specs in `tests/fixtures/`. |
| `tests/cli.rs` | Runs the real binary against hand-built wiremock servers: auth, the config file, `--all` for each paging style, `raw`, text output, errors, and that only `GET` is ever sent. |
| `tests/{jira,agile,confluence,bitbucket}.rs` | Runs every command against a mock server built from the product's OpenAPI spec in `specs/`. |

The mock server (`tests/support/mod.rs`) reads an OpenAPI 3 or Swagger 2 file
and registers a route for every `GET` operation. Each route:

- requires the test user's Basic auth header
- requires the operation's mandatory query parameters
- answers with the spec's example, or a value generated from the response schema

Missing or wrong credentials get `401`, and paths that aren't in the spec get
`404`. A command passes only if it hits a real endpoint and prints exactly
what the spec says it returns.

The specs are Jira 9.12.0 and 10.0, Confluence 10.2.15 and Bitbucket 10.2. See
[`specs/README.md`](specs/README.md) for their sources and how to refresh them.

## Suggested future products

- **Jira Service Management**: service desks, queues, requests, customers,
  organizations (`/rest/servicedeskapi`).
- **Assets (formerly Insight)**: object schemas, objects, AQL search
  (`/rest/insight/1.0` or `/rest/assets/1.0`).
- **Bamboo**: plans, build results, deployments (`/rest/api/latest`). Atlassian
  publishes no OpenAPI spec for it, so its commands would need a hand-written
  spec to test against.
- **Crowd**: users, groups, memberships, directories (`/rest/usermanagement/1`).
- **Fisheye / Crucible**: repositories, changesets, code reviews
  (`/rest-service`, `/rest-service-fe`).
- **Bitbucket Mesh / Confluence Team Calendars / Jira Portfolio (Advanced
  Roadmaps)**: smaller APIs, worth adding when needed.

## Possible next steps

- Write commands (create issue, comment, approve pull request, ...), behind an
  explicit flag.
- Personal access token (Bearer) auth, which every DC product now supports.
- Named profiles for several servers of the same product.
- Field selection or table output.
