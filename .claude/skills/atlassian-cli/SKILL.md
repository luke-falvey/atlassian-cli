---
name: atlassian-cli
description: Read and change data in Atlassian Data Center (self-hosted Jira, Jira Software, Zephyr Scale, Confluence, Bitbucket) with the `atlassian` CLI. Use when asked to look up, list or summarise Jira issues, projects, boards, sprints or epics; Zephyr Scale test cases, test runs (cycles), test plans or test results; search Jira issues or Confluence content by text; Confluence pages, spaces, comments, attachments or page history; or Bitbucket projects, repositories, branches, commits, pull requests or file contents. Also use to create, update, comment on, transition, assign or link Jira issues; manage sprints, epics and the backlog; create Zephyr Scale test cases, runs and plans or record test results; create, edit, label or comment on Confluence pages; or create branches and tags and open, comment on, approve, merge or decline Bitbucket pull requests. Writes only work where the user has allowed them.
---

# Using the `atlassian` CLI

`atlassian` is a client for Atlassian **Data Center** (self-hosted) products.
Commands print JSON. Most commands only read (HTTP GET); commands marked
**[write]** in `--help` and the reference create, change or delete things.

```
atlassian <product> <resource> <action> [args] [options]
```

| Product | Covers | REST API |
|---|---|---|
| `jira` | issues (by key, text search, or listed by project, assignee, status, type, dates), projects, fields | `/rest/api/2` |
| `agile` | Jira Software boards, sprints, epics, backlog (alias `jira-software`) | `/rest/agile/1.0` |
| `zephyr` | Zephyr Scale test cases, test runs (cycles), test plans, results, folders, environments (alias `zephyr-scale`) | `/rest/atm/1.0` |
| `confluence` | text search, spaces, pages/blog posts, page trees, comments, attachments, labels, history | `/rest/api` |
| `bitbucket` | projects, repos, branches, tags, commits, pull requests, files, users | `/rest/api/latest` |

**Full list of commands and options:** [reference.md](reference.md), generated
from the code. You can also run `atlassian <product> --help`, or `--help` at any
level.

## Rules

- **Writes need the user's go-ahead, and their setup.** Only run a
  **[write]** command when the user asked for that change, and say exactly
  what you will change first if the request is ambiguous. Writes are refused
  unless the user has turned them on: a `read-only: ...` error means nothing
  was sent. Then stop and tell the user; don't retry with `raw` or any other
  way. Never invent a command.
- **Read before you write.** Look the thing up first (`issue get`,
  `issue transitions`, `content get`, `pull-request get`) so you change the
  right issue, page or pull request, then show the user what changed.
- **Deletes are permanent** (`jira issue delete`, `confluence content delete`,
  `agile sprint delete`, `zephyr test-run delete`, `bitbucket branch delete`): only run them when the
  user asked for that exact deletion.
- **No query languages.** There is no JQL, CQL or TQL. Find Jira issues with
  `jira issue list` and its filters, or by text with `jira issue search
  "<text>"` (same filters). Find Confluence content by text with
  `confluence search "<text>"` (`--space`, `--type`, `--title-only`), or by
  space, title or page tree (`content list`, `children`, `descendants`).
- **Text search matches words, not substrings.** Words match separately,
  with stemming. For an exact phrase, put double quotes inside the argument:
  `atlassian confluence search '"release checklist"'`. `*` and `?` are
  wildcards. Search results don't include page bodies; fetch a page with
  `content get <id> --expand body.storage` to read it.
- **Stay in scope.** The CLI may only be allowed to reach certain Jira
  projects, Confluence spaces and Bitbucket repositories, for reads and
  writes alike. Commands outside them fail with `blocked by scope: ...`,
  which names what is allowed. Don't
  look for another way to reach blocked data; tell the user what was blocked.
  Only fetch what the question needs: prefer a specific project, space or
  repository over listing everything.
- **Boards, sprints and epics are under `agile`**, not `jira`. Zephyr Scale
  test management is under `zephyr`.
- **`--all` for complete lists.** List commands return one page by default
  (`--start`, `--limit`). `--all` follows every page and prints a single
  **JSON array** of the items, without the page wrapper.
- **Pipe `--compact` into `jq`** to pick out fields:
  `atlassian jira issue list --project ABC --open --all --compact | jq -r '.[] | "\(.key) \(.fields.summary)"'`
- **Narrow responses with `--fields` (Jira) or `--expand`.** Confluence omits
  page bodies unless asked: `--expand body.storage`.
- **`raw` reaches endpoints without a command**, where it's allowed (it's
  often blocked by scope):
  `atlassian jira raw /rest/api/2/issue/ABC-1/editmeta -q expand=projects`.
  The path starts with the product's `/rest/...` prefix. `-X POST|PUT|DELETE`
  with `--data '<json>'` sends a write; prefer a dedicated command.
- **Setting Jira fields:** `--field name=text` sets a string;
  `--field name:=json` sets anything else, e.g. `--field customfield_10010:=5`
  or `--field 'fixVersions:=[{"name":"1.0"}]'`. Find field ids with
  `jira field list` and what an issue accepts with
  `jira raw /rest/api/2/issue/ABC-1/editmeta`.
- **Confluence bodies** are storage format (XHTML) by default:
  `--body '<p>Hello</p>'`, or `--body-file page.html`. Use
  `--representation wiki` for wiki markup. `content update` looks up and
  bumps the version number itself.
- **IDs:**
  - Jira issues use keys (`ABC-123`).
  - Confluence content uses numeric ids (the `pageId` in a page URL). Find
    them with `content list --space KEY --title "..."`, or by walking a page
    tree with `content children` / `content descendants`.
  - Bitbucket repos are `PROJECT REPO-SLUG`; personal projects are
    `~username`.
  - Zephyr Scale keys: test cases `ABC-T12`, test runs `ABC-R3` (`ABC-C3`
    on older servers), test plans `ABC-P1`.
- **Connection settings and credentials are set up by the user.** Don't read,
  create or edit any config files, and don't pass `--config`, `--base-url` or `--ca-cert`.
  If a command fails with a configuration or authentication error, stop and
  tell the user the error message.


## Worked tasks

| Task | Command(s) |
|---|---|
| Who am I logged in as? | `atlassian jira myself` · `atlassian confluence user current` |
| My open issues | `atlassian jira issue list --assignee me --open --order-by priority --fields summary,status,priority --all` |
| One issue in full, with history | `atlassian jira issue get ABC-123 --expand changelog,renderedFields` |
| Issues updated in the last week in a project | `atlassian jira issue list --project ABC --updated-since 7d --fields summary,updated --all` |
| Open bugs in a project, by status | `atlassian jira issue list --project ABC --type Bug --status "In Progress" --status "To Do" --fields summary,status --all` |
| Issues mentioning some text | `atlassian jira issue search "login timeout" --project ABC --fields summary,status --limit 20` |
| Open issues with a phrase in the summary | `atlassian jira issue search '"null pointer"' --summary-only --open --fields summary,status --all` |
| Comments on an issue | `atlassian jira issue comments ABC-123 --all` |
| What a project contains | `atlassian jira project get ABC` · `jira project components ABC` · `jira project versions ABC` |
| Find a board, then its active sprint's issues | `atlassian agile board list --project ABC` → `atlassian agile board sprints <boardId> --state active` → `atlassian agile sprint issues <sprintId> --fields summary,status --all` |
| A board's backlog | `atlassian agile board backlog <boardId> --all` |
| Pages edited since a date in a space | `atlassian confluence content list --space DEV --type page --expand version --all --compact \| jq '[.[] \| select(.version.when >= "2026-10-19") \| {id, title, when: .version.when}]'` |
| Pages about a topic | `atlassian confluence search "deployment runbook" --space DEV --type page --limit 10 --compact \| jq '.results[] \| {id, title}'` |
| A page by part of its title | `atlassian confluence search runbook --title-only --space DEV` |
| Recently changed pages mentioning something | `atlassian confluence search "postgres" --updated-since 14d --order-by updated --expand version` |
| Read a page's content | `atlassian confluence content get <pageId> --expand body.storage,version` |
| A page by title | `atlassian confluence content list --space DEV --title "Release checklist" --expand version` |
| A page as it was at an earlier version | `atlassian confluence content get <pageId> --version 3 --status historical --expand body.storage,version`. Confluence only returns a past version with `--status historical`. For version numbers, see the current one with `atlassian confluence content get <pageId> --expand version` (`version.number`), or the previous one with `atlassian confluence content history <pageId> --expand previousVersion`. |
| Direct child pages | `atlassian confluence content children <pageId> --all` |
| All pages below a page, at any depth | `atlassian confluence content descendants <pageId> --all` |
| Who changed a page | `atlassian confluence content history <pageId> --expand contributors.publishers.users,previousVersion` |
| Repos in a project | `atlassian bitbucket repo list PROJ --all` |
| Open PRs into main | `atlassian bitbucket pull-request list PROJ repo --state OPEN --at refs/heads/main --all` |
| Review state of a PR | `atlassian bitbucket pull-request get PROJ repo 42` · `bitbucket pull-request activities PROJ repo 42 --all` |
| Files changed by a PR | `atlassian bitbucket pull-request changes PROJ repo 42 --all` |
| A file at a branch or commit | `atlassian bitbucket file content PROJ repo path/to/file --at refs/heads/main` (prints raw text, not JSON) |
| Test cases in a folder | `atlassian zephyr test-case search --project ABC --folder /Regression --fields key,name,status --all` |
| Tests covering an issue, and how they last went | `atlassian zephyr test-case for-issue ABC-123` → `atlassian zephyr test-case latest-result <caseKey>` |
| Results of a test cycle | `atlassian zephyr test-run get <runKey>` · `atlassian zephyr test-run results <runKey>` |
| Recent commits touching a path | `atlassian bitbucket commit list PROJ repo --path src/ --limit 20` |

### Changing things ([write] commands)

| Task | Command(s) |
|---|---|
| File a bug | `atlassian jira issue create --project ABC --type Bug --summary "Login times out" --description "Steps: ..." --priority High --label auth` |
| Create a sub-task | `atlassian jira issue create --project ABC --type Sub-task --parent ABC-123 --summary "Write tests"` |
| Change fields or labels | `atlassian jira issue update ABC-123 --summary "New title" --add-label urgent --remove-label triage` |
| Set a custom field | `atlassian jira issue update ABC-123 --field customfield_10010:=8` |
| Comment on an issue | `atlassian jira issue add-comment ABC-123 "Fixed in build 42."` |
| Move an issue to another status | `atlassian jira issue transitions ABC-123` → `atlassian jira issue transition ABC-123 "In Progress"` (name, target status or id) |
| Resolve an issue | `atlassian jira issue transition ABC-123 Done --resolution Done --comment "Shipped"` |
| Assign / unassign | `atlassian jira issue assign ABC-123 alice` · `atlassian jira issue assign ABC-123 none` |
| Log time | `atlassian jira issue add-worklog ABC-123 --time-spent "1h 30m" --comment "Code review"` |
| Link two issues | `atlassian jira issue link --type Blocks --inward ABC-1 --outward ABC-2` |
| Plan a sprint | `atlassian agile sprint create --board <boardId> --name "Sprint 12" --goal "Ship login"` → `atlassian agile sprint move-issues <sprintId> ABC-1 ABC-2` |
| Start / close a sprint | `atlassian agile sprint update <sprintId> --state active --start 2026-01-05T09:00:00.000Z --end 2026-01-19T17:00:00.000Z` · `atlassian agile sprint update <sprintId> --state closed` |
| Put issues back in the backlog | `atlassian agile backlog move ABC-1 ABC-2` |
| Add issues to an epic | `atlassian agile epic move-issues ABC-42 ABC-1 ABC-2` |
| Write a test case | `atlassian zephyr test-case create --project ABC --name "Login works" --folder /Regression --issue ABC-123 --step "Open /login \| The form shows" --step "Sign in \| The dashboard shows"` |
| Run tests and record results | `atlassian zephyr test-run create --project ABC --name "Sprint 12" --test-case ABC-T1 --test-case ABC-T2` → `atlassian zephyr test-run add-result <runKey> ABC-T1 --status Pass --environment Chrome` |
| Fix the latest result | `atlassian zephyr test-run update-result <runKey> ABC-T1 --status Fail --comment "Times out"` |
| Create a test case folder | `atlassian zephyr folder create --project ABC --name /Regression/Login --type test-case` |
| Create a child page | `atlassian confluence content create --space DEV --title "Release 1.2" --parent <pageId> --body '<p>Notes</p>'` |
| Edit a page | `atlassian confluence content get <pageId> --expand body.storage,version` → `atlassian confluence content update <pageId> --body-file page.html --message "Add rollback steps"` |
| Rename a page | `atlassian confluence content update <pageId> --title "New title"` (the body is kept) |
| Comment on or label a page | `atlassian confluence content add-comment <pageId> --body '<p>Reviewed.</p>'` · `atlassian confluence content add-label <pageId> reviewed` |
| Branch and tag | `atlassian bitbucket branch create PROJ repo feature/login --from main` · `atlassian bitbucket tag create PROJ repo v1.2.0 --from main --message "Release 1.2.0"` |
| Open a pull request | `atlassian bitbucket pull-request create PROJ repo --from feature/login --title "Add login" --reviewer bob` (targets the default branch unless `--to`) |
| Review a pull request | `atlassian bitbucket pull-request comment PROJ repo 42 "LGTM"` · `atlassian bitbucket pull-request approve PROJ repo 42` |
| Merge or decline | `atlassian bitbucket pull-request merge PROJ repo 42` · `atlassian bitbucket pull-request decline PROJ repo 42 --comment "Superseded by #43"` |

Write commands print the server's response: usually the created or updated
object (with its new key or id). When the server returns no body, they print
`{"status": 204}` (or whichever success status it sent).

## Output shapes

Without `--all`, list commands print the server's page object. With `--all`
they print only the items as one array. Where the items are on a page:

| Product | Page fields | Items in |
|---|---|---|
| Jira issue list, issue search | `startAt`, `maxResults`, `total` | `issues` |
| Jira comments, worklogs | `startAt`, `maxResults`, `total` | `comments`, `worklogs` |
| Jira dashboards | `startAt`, `maxResults`, `total` | `dashboards` |
| Jira group members, agile | `startAt`, `maxResults`, `isLast` | `values` (agile issue lists: `issues`) |
| Confluence (search too) | `start`, `limit`, `size`, `_links.next` | `results` |
| Bitbucket | `start`, `limit`, `isLastPage`, `nextPageStart` | `values` |

Some endpoints return a plain array, e.g. `jira project list`,
`jira field list`, most `list` lookups and the Zephyr Scale searches. `--all` leaves
those unchanged.

## Troubleshooting

| Error | Meaning and fix |
|---|---|
| Configuration errors: `no base URL`, `no username`, `no password`, `could not read config file`, `invalid config file`, or a TLS or certificate error | The CLI isn't set up for this product. Stop, and tell the user the error; they manage the configuration. |
| `returned 401 Unauthorized` | The configured credentials were rejected (wrong, expired, or the account is locked). Stop, and tell the user. |
| `blocked by scope: ...` | That project, space, repository or command is outside what the CLI may reach. Nothing was sent. Don't retry another way; tell the user what was blocked. |
| `read-only: ...` | Writes are turned off. Nothing was sent. Stop and tell the user; only they can allow writes. |
| `no transition called ...` | The issue's workflow doesn't offer that transition now; the message lists the ones it does. |
| `returned 409 Conflict` | Someone changed the page or pull request at the same time, or it's in the wrong state (e.g. merging a PR with conflicts). Re-read it, then retry if it still makes sense. |
| `returned 400 Bad Request` on a write | A field is missing or invalid; the message says which. For Jira, check `jira raw /rest/api/2/issue/ABC-1/editmeta` (or `createmeta` for new issues). |
| `warning: stopped at N results` | `--all` hit its result limit. Narrow the request (a project, status, date or space) rather than paging further. |
| `returned 403` | The user can't see that resource. |
| `returned 404` | Wrong key or id. If valid ids return 404 too, the CLI's server address may be wrong; tell the user. |

Exit status is 0 on success and 1 on any error. Errors go to stderr, prefixed
with `error:`.
