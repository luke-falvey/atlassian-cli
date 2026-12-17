# atlassian-cli

A command line client for Atlassian **Data Center** products, written in Rust
with [clap](https://docs.rs/clap) and [reqwest](https://docs.rs/reqwest).

```
atlassian <product> <resource> <action> [args]
```

| Product      | Command      | REST API            |
|--------------|--------------|---------------------|
| Jira         | `jira`       | `/rest/api/2`       |
| Jira Software (Agile) | `agile` (alias `jira-software`) | `/rest/agile/1.0` |
| Zephyr Scale (test management app for Jira) | `zephyr` (alias `zephyr-scale`) | `/rest/atm/1.0` |
| Confluence   | `confluence` | `/rest/api`         |
| Bitbucket    | `bitbucket`  | `/rest/api/latest`  |

Every product can be read, and written to: create and update Jira issues,
comment, transition, manage sprints, record Zephyr Scale test results, edit Confluence pages, open and merge
Bitbucket pull requests, and more. **Writes are off until you turn them on**
with `read_only = false` in the config file (see
[Allowing writes](#allowing-writes-read_only)); until then the CLI only sends
`GET` requests, as earlier versions did.

## Install

Download a binary from the
[Releases page](https://github.com/luke-falvey/atlassian-cli/releases). There
are builds for `linux-amd64`, `linux-arm64`, `macos-amd64` (Intel) and
`macos-arm64` (Apple Silicon):

```sh
version=v0.4.0 platform=linux-amd64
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

# Write commands are refused unless this is false (default: true).
read_only = false

[jira]          # also used by `agile` (Jira Software) and `zephyr` (Zephyr Scale)
base_url = "https://jira.example.com"

[confluence]
base_url = "https://wiki.example.com/confluence"   # include any context path
username = "svc-confluence"                        # optional per-product override
password = "other-password"

read_only = true                                   # optional per-product override

[bitbucket]
base_url = "https://bitbucket.example.com"
ca_cert = "/etc/ssl/corp-ca.pem"                   # optional extra CA certificate
```

```sh
chmod 600 ~/.atlassian.toml
```

- **Sections:** each product reads its own section: `[jira]`, `[confluence]`
  or `[bitbucket]`. `agile` and `zephyr` use `[jira]`, because Jira serves
  the Jira Software and Zephyr Scale APIs.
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
| `--read-only` (or `ATLASSIAN_READ_ONLY=1`) | refuses writes for this run, whatever `read_only` says |

### Allowing writes (`read_only`)

Commands marked **[write]** in `--help` create, change or delete data. They
are refused unless the config file allows them:

| Setting | Effect |
|---|---|
| no `read_only` anywhere | writes refused (the default, so upgrading never turns writes on) |
| `read_only = false` at the top | writes allowed for every product |
| `read_only = true` / `false` in `[jira]`, `[confluence]` or `[bitbucket]` | overrides the top-level value for that product (`[jira]` also covers `agile` and `zephyr`) |
| `--read-only` or `ATLASSIAN_READ_ONLY=1` | writes refused for this run |

- **Checked first.** A refused write fails with `read-only: ...` before
  anything is sent, and is recorded in the request log as `denied`.
- **Only the file turns writes on.** There is deliberately no flag or
  environment variable that allows writes, so an agent that can only run the
  CLI can't enable them.
- **`raw` too:** `raw -X POST|PUT|DELETE` is a write like any other.
- **Scope still applies.** A write must also be inside the product's
  `scope` (below): you can't comment on an issue in a project you can't read.

A useful setup for an agent is one config file with writes on only where it
needs them, e.g. `read_only = true` at the top and `read_only = false` in
`[jira]`, plus a `[jira.scope]`.
### Limiting what the CLI can reach (`scope`)

Give a product a `scope` table to limit it to the projects, spaces or
repositories a task needs. This matters most when an LLM agent drives the CLI.

```toml
[jira.scope]                       # also limits `agile` and `zephyr`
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

- **Direct reads and writes are checked before anything is sent.** This
  covers issue keys, project keys, space keys and `PROJECT/repo` arguments.
  A write that touches several things (linking two issues, moving issues
  into a sprint, a page and its parent) needs all of them to be allowed.
- **Ids that don't show their project are looked up first:**
  - A Confluence page id: its space is fetched and checked.
  - A board: the projects it shows must all be allowed.
  - A sprint: checked through its board.
  - An epic id: its key is fetched and checked.
  - Zephyr Scale keys (`ABC-T12`, `ABC-R3`, `ABC-P1`) are checked by the
    project in the key; no lookup is needed.
- **Lists are limited and filtered.**
  - `jira issue list` and `jira issue search` only query the allowed
    projects, and `confluence search` only the allowed spaces.
  - `confluence space list` only asks for the allowed spaces.
  - `agile board list` and `confluence content list` need an allowed
    `--project` or `--space`. Zephyr searches always need `--project`.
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
- time, product, HTTP method, URL with its query, HTTP status and item count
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
atlassian zephyr test-case search --project ABC --folder /Regression --status Approved
atlassian zephyr test-run results ABC-R12
atlassian confluence content list --space DEV --type page --limit 10
atlassian confluence content get 123456 --expand body.storage,version
atlassian confluence search "release checklist" --space DEV --type page
atlassian bitbucket pull-request list PROJ my-repo --state OPEN
atlassian bitbucket file content PROJ my-repo README.md --at refs/heads/main

# Any GET endpoint that has no command yet:
atlassian jira raw /rest/api/2/application-properties -q key=jira.title
```

Writes (with `read_only = false`):

```sh
atlassian jira issue create --project ABC --type Bug --summary "Login times out" --label auth
atlassian jira issue update ABC-123 --add-label urgent --field customfield_10010:=8
atlassian jira issue transition ABC-123 "In Progress" --comment "Picking this up"
atlassian jira issue add-comment ABC-123 "Fixed in build 42."
atlassian agile sprint create --board 42 --name "Sprint 12" --goal "Ship login"
atlassian agile sprint move-issues 1001 ABC-123 ABC-124
atlassian zephyr test-case create --project ABC --name "Login works" --step "Open /login | The form shows"
atlassian zephyr test-run create --project ABC --name "Sprint 12" --test-case ABC-T1 --test-case ABC-T2
atlassian zephyr test-run add-result ABC-R12 ABC-T1 --status Pass --environment Chrome
atlassian confluence content create --space DEV --title "Release 1.2" --parent 123456 --body-file notes.html
atlassian confluence content update 123456 --body '<p>New text</p>' --message "Refresh"
atlassian bitbucket pull-request create PROJ my-repo --from feature/login --title "Add login" --reviewer bob
atlassian bitbucket pull-request merge PROJ my-repo 42

# Any endpoint, with a JSON body inline, from a file (@body.json) or stdin (-):
atlassian jira raw -X PUT /rest/api/2/issue/ABC-123 --data '{"fields": {"summary": "New"}}'
```

### Write commands

- **Jira fields:** `--field name=text` sets a string, `--field name:=json`
  any other JSON value. `--data` gives a starting request body (inline,
  `@FILE` or `-` for stdin); the other options are applied on top.
- **Lookups done for you:** `jira issue transition` accepts a transition's
  name, its target status or its id; `confluence content update` fetches and
  increments the page version (and keeps the body on a title-only change);
  `bitbucket pull-request merge|decline|reopen|update` send the pull
  request's current version; `pull-request create` targets the default
  branch unless `--to` is given. These lookups are `GET`s, logged like any
  other request.
- **Output:** the server's response, usually the created or changed object.
  When the server sends no body (often `204 No Content`), the CLI prints
  `{"status": 204}`.

Use `--help` at any level (`atlassian bitbucket --help`,
`atlassian jira issue --help`) to see the resources, actions and options.

### Zephyr Scale

`zephyr` covers the Zephyr Scale Server / Data Center API (`/rest/atm/1.0`),
served by the Jira instance with the Jira base URL and credentials. It is not
for Zephyr Squad or Zephyr Scale Cloud.

- **Keys:** test cases look like `ABC-T12`, test runs (cycles) `ABC-R3`
  (`ABC-C3` on older servers) and test plans `ABC-P1`.
- **Searches** (`test-case search`, `test-run search`, `test-plan search`)
  take `--project` and fixed filters such as `--folder`, `--status` and
  `--label`; the CLI builds the TQL query and quotes every value.
- **Test runs** get their test cases when created (`--test-case`, repeated);
  the API can't add cases later. Record results with
  `test-run add-result RUN CASE`, or amend the latest one with
  `update-result`. `test-case add-result` records a result outside any run.
- **Steps:** `--step "action | expected result"`, repeated, replaces a test
  case's whole script. `--field` and `--data` reach any other field, e.g.
  `--field customFields:='{"Team":"Web"}'`.
- Endpoints without a command can be called with `atlassian jira raw`,
  e.g. `atlassian jira raw /rest/atm/1.0/testcase/ABC-T1/attachments`.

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
page and prints the items as one JSON array. Zephyr Scale pages carry no total,
so there `--all` stops at the first page shorter than the page size.

## Commands

| Product | Resources |
|---------|-----------|
| `jira` | `server-info`, `myself`, `issue` (list, search, get, comments, worklogs, transitions, watchers, votes, remote-links; **write:** create, update, delete, assign, transition, add-comment, edit-comment, delete-comment, add-worklog, add-watcher, remove-watcher, link, add-remote-link), `project` (list, get, components, versions, statuses, roles), `user` (get, search), `group` (members, search), `field`, `issue-type`, `issue-link-type`, `priority`, `status`, `resolution`, `filter` (get, favourite), `dashboard`, `raw` |
| `agile` | `board` (list, get, configuration, sprints, issues, backlog, epics), `sprint` (get, issues; **write:** create, update, delete, move-issues), `epic` (get, issues; **write:** move-issues, remove-issues), `backlog` (**write:** move), `raw` |
| `zephyr` | `test-case` (get, search, for-issue, latest-result; **write:** create, update, delete, add-result), `test-run` (get, search, results; **write:** create, delete, add-result, update-result), `test-plan` (get, search; **write:** create, update, delete), `folder` (**write:** create), `environment` (list) |
| `confluence` | `space` (list, get, content), `content` (list, get, children, descendants, attachments, comments, labels, history; **write:** create, update, delete, add-comment, add-label, remove-label), `search`, `user` (current, get), `group` (list, members), `raw` |
| `bitbucket` | `application-properties`, `project`, `repo`, `branch` (list, default; **write:** create, delete), `tag` (list; **write:** create), `commit` (list, get, changes), `pull-request` (list, get, activities, changes, commits; **write:** create, update, comment, approve, unapprove, merge, decline, reopen), `file` (list, browse, content), `user`, `group`, `raw` (any method) |

## Using with Claude and other LLM agents

The repo ships an [Agent Skill](.claude/skills/atlassian-cli/SKILL.md) that
teaches an agent how to use `atlassian`:
- when to use it, and how to handle writes (only when asked, and stop on a
  `read-only` error)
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
| `tests/cli.rs` | Runs the real binary against hand-built wiremock servers: auth, the config file, `--all` for each paging style, `raw`, text output, errors, and that reads only ever send `GET`. |
| `tests/write.rs` | Write commands end to end: refused by default and with `--read-only` (nothing sent), the per-product `read_only` override, scope checks on writes, request bodies, and the lookups (transition names, page versions, pull request versions, default branch). |
| `tests/{jira,agile,zephyr,confluence,bitbucket}.rs` | Runs every command, reads and writes, against a mock server built from the product's OpenAPI spec in `specs/`. |

The mock server (`tests/support/mod.rs`) reads an OpenAPI 3 or Swagger 2 file
and registers a route for every `GET`, `POST`, `PUT` and `DELETE` operation.
Each route:

- matches the method as well as the path
- requires the test user's Basic auth header
- requires the operation's mandatory query parameters
- requires a JSON request body when the spec marks the body as required
- answers with the spec's example, or a value generated from the response schema

Missing or wrong credentials get `401`, and paths that aren't in the spec get
`404`. A command passes only if it hits a real endpoint and prints exactly
what the spec says it returns.

The specs are Jira 9.12.0 and 10.0, Confluence 10.2.15 and Bitbucket 10.2,
plus a hand-written (unofficial) Zephyr Scale spec. See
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

- More write commands: attachments, Jira versions and components, Confluence
  page moves and restrictions, pull request tasks.
- Personal access token (Bearer) auth, which every DC product now supports.
- Named profiles for several servers of the same product.
- Field selection or table output.
