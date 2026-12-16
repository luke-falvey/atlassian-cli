//! Jira Software (Agile) REST API (`/rest/agile/1.0`). Served by the Jira
//! instance, so it uses the Jira base URL.

use anyhow::Result;
use clap::{Subcommand, ValueEnum};
use serde_json::{Map, Value, json};

use super::RawArgs;
use crate::request::{ApiRequest, Guard, PageArgs, PageStyle, seg};

const API: &str = "/rest/agile/1.0";

#[derive(Debug, Clone, Subcommand)]
pub enum AgileCommand {
    /// Scrum and Kanban boards.
    #[command(subcommand)]
    Board(BoardCmd),
    /// Sprints.
    #[command(subcommand)]
    Sprint(SprintCmd),
    /// Epics.
    #[command(subcommand)]
    Epic(EpicCmd),
    /// The backlog.
    #[command(subcommand)]
    Backlog(BacklogCmd),
    /// Call any Jira Software REST path (GET by default).
    Raw(RawArgs),
}

#[derive(Debug, Clone, Subcommand)]
pub enum BoardCmd {
    /// List boards.
    List {
        /// `scrum` or `kanban`.
        #[arg(long = "type")]
        board_type: Option<String>,
        /// Only boards whose name contains this text.
        #[arg(long)]
        name: Option<String>,
        /// Only boards for this project key or id.
        #[arg(long)]
        project: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Get a board by id.
    Get {
        /// Board id (from `agile board list`).
        id: String,
    },
    /// Board configuration (columns, estimation, ranking).
    Configuration {
        /// Board id (from `agile board list`).
        id: String,
    },
    /// Sprints on a board.
    Sprints {
        /// Board id (from `agile board list`).
        id: String,
        /// Comma-separated states: `future`, `active`, `closed`.
        #[arg(long)]
        state: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Issues on a board.
    Issues {
        /// Board id (from `agile board list`).
        id: String,
        #[command(flatten)]
        filter: IssueFilter,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Issues in a board's backlog.
    Backlog {
        /// Board id (from `agile board list`).
        id: String,
        #[command(flatten)]
        filter: IssueFilter,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Epics on a board.
    Epics {
        /// Board id (from `agile board list`).
        id: String,
        /// Only epics that are done (`true`) or not done (`false`).
        #[arg(long)]
        done: Option<bool>,
        #[command(flatten)]
        page: PageArgs,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum SprintCmd {
    /// Get a sprint by id.
    Get {
        /// Sprint id (from `agile board sprints`).
        id: String,
    },
    /// Issues in a sprint.
    Issues {
        /// Sprint id (from `agile board sprints`).
        id: String,
        #[command(flatten)]
        filter: IssueFilter,
        #[command(flatten)]
        page: PageArgs,
    },
    /// [write] Create a sprint on a board. It starts as a future sprint.
    Create {
        /// Board id (from `agile board list`).
        #[arg(long)]
        board: String,
        /// Sprint name.
        #[arg(long)]
        name: String,
        #[command(flatten)]
        dates: SprintFields,
    },
    /// [write] Rename, start, close or reschedule a sprint. Only the given
    /// options change.
    Update {
        /// Sprint id (from `agile board sprints`).
        id: String,
        /// New name.
        #[arg(long)]
        name: Option<String>,
        /// `active` starts a future sprint (needs `--start` and `--end` if
        /// it has no dates); `closed` completes an active one.
        #[arg(long, value_enum)]
        state: Option<SprintState>,
        #[command(flatten)]
        dates: SprintFields,
    },
    /// [write] Delete a sprint. Its issues go back to the backlog.
    Delete {
        /// Sprint id (from `agile board sprints`).
        id: String,
    },
    /// [write] Move issues into a sprint.
    MoveIssues {
        /// Sprint id (from `agile board sprints`).
        id: String,
        /// Issue keys, e.g. `ABC-1 ABC-2`.
        #[arg(required = true)]
        issues: Vec<String>,
    },
}

/// Dates and goal of a sprint.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct SprintFields {
    /// Start date, e.g. `2026-01-05T09:00:00.000Z`.
    #[arg(long)]
    pub start: Option<String>,
    /// End date, e.g. `2026-01-19T17:00:00.000Z`.
    #[arg(long)]
    pub end: Option<String>,
    /// Sprint goal.
    #[arg(long)]
    pub goal: Option<String>,
}

impl SprintFields {
    fn add_to(&self, body: &mut Map<String, Value>) {
        for (key, value) in [
            ("startDate", &self.start),
            ("endDate", &self.end),
            ("goal", &self.goal),
        ] {
            if let Some(v) = value {
                body.insert(key.into(), json!(v));
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SprintState {
    Future,
    Active,
    Closed,
}

#[derive(Debug, Clone, Subcommand)]
pub enum BacklogCmd {
    /// [write] Move issues out of their sprints, back to the backlog.
    Move {
        /// Issue keys, e.g. `ABC-1 ABC-2`.
        #[arg(required = true)]
        issues: Vec<String>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum EpicCmd {
    /// Get an epic by id or key.
    Get {
        /// Epic id or issue key, e.g. `ABC-42`.
        id: String,
    },
    /// Issues in an epic.
    Issues {
        /// Epic id or issue key, e.g. `ABC-42`.
        id: String,
        #[command(flatten)]
        filter: IssueFilter,
        #[command(flatten)]
        page: PageArgs,
    },
    /// [write] Add issues to an epic (moving them out of any other epic).
    MoveIssues {
        /// Epic id or issue key, e.g. `ABC-42`.
        id: String,
        /// Issue keys, e.g. `ABC-1 ABC-2`.
        #[arg(required = true)]
        issues: Vec<String>,
    },
    /// [write] Take issues out of their epic.
    RemoveIssues {
        /// Issue keys, e.g. `ABC-1 ABC-2`.
        #[arg(required = true)]
        issues: Vec<String>,
    },
}

/// Each issue must be allowed, plus `owner` when given.
fn issues_guard(owner: Option<Guard>, issues: &[String]) -> Guard {
    let mut guards: Vec<Guard> = owner.into_iter().collect();
    guards.extend(issues.iter().map(|k| Guard::JiraIssue(k.clone())));
    Guard::All(guards)
}

/// Options shared by the agile issue listings. There is no JQL filter: the
/// board, sprint or epic decides which issues are listed.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct IssueFilter {
    /// Comma-separated fields to return.
    #[arg(long)]
    pub fields: Option<String>,
}

fn p(rest: &str) -> String {
    format!("{API}{rest}")
}

/// An issue listing under `owner` (a board, sprint or epic).
fn issues(path: String, owner: Guard, filter: &IssueFilter, page: &PageArgs) -> ApiRequest {
    ApiRequest::get(path)
        .opt("fields", filter.fields.as_ref())
        .paged(PageStyle::Jira, page)
        .guard(Guard::AgileIssues(Box::new(owner)))
}

impl AgileCommand {
    pub fn to_request(&self) -> Result<ApiRequest> {
        let board = |id: &str, rest: &str| p(&format!("/board/{}{rest}", seg(id)));
        let on_board = |id: &str| Guard::AgileBoard(id.to_string());
        let sprint = |id: &str| Guard::AgileSprint(id.to_string());
        let epic = |id: &str| Guard::AgileEpic(id.to_string());
        Ok(match self {
            AgileCommand::Board(cmd) => match cmd {
                BoardCmd::List {
                    board_type,
                    name,
                    project,
                    page,
                } => ApiRequest::get(p("/board"))
                    .opt("type", board_type.as_ref())
                    .opt("name", name.as_ref())
                    .opt("projectKeyOrId", project.as_ref())
                    .paged(PageStyle::Jira, page)
                    .guard(Guard::AgileBoardList(project.clone())),
                BoardCmd::Get { id } => ApiRequest::get(board(id, "")).guard(on_board(id)),
                BoardCmd::Configuration { id } => {
                    ApiRequest::get(board(id, "/configuration")).guard(on_board(id))
                }
                BoardCmd::Sprints { id, state, page } => ApiRequest::get(board(id, "/sprint"))
                    .opt("state", state.as_ref())
                    .paged(PageStyle::Jira, page)
                    .guard(on_board(id)),
                BoardCmd::Issues { id, filter, page } => {
                    issues(board(id, "/issue"), on_board(id), filter, page)
                }
                BoardCmd::Backlog { id, filter, page } => {
                    issues(board(id, "/backlog"), on_board(id), filter, page)
                }
                BoardCmd::Epics { id, done, page } => {
                    let mut req = ApiRequest::get(board(id, "/epic"))
                        .opt("done", *done)
                        .paged(PageStyle::Jira, page);
                    // Epics are issues: drop any from other projects.
                    req.guard = Guard::AgileIssues(Box::new(on_board(id)));
                    req
                }
            },
            AgileCommand::Sprint(cmd) => match cmd {
                SprintCmd::Get { id } => {
                    ApiRequest::get(p(&format!("/sprint/{}", seg(id)))).guard(sprint(id))
                }
                SprintCmd::Issues { id, filter, page } => issues(
                    p(&format!("/sprint/{}/issue", seg(id))),
                    sprint(id),
                    filter,
                    page,
                ),
                SprintCmd::Create { board, name, dates } => {
                    let board_id: u64 = board
                        .parse()
                        .map_err(|_| anyhow::anyhow!("board id `{board}` is not a number"))?;
                    let mut body = Map::new();
                    body.insert("name".into(), json!(name));
                    body.insert("originBoardId".into(), json!(board_id));
                    dates.add_to(&mut body);
                    ApiRequest::post(p("/sprint"))
                        .json(Value::Object(body))
                        .guard(on_board(board))
                }
                SprintCmd::Update {
                    id,
                    name,
                    state,
                    dates,
                } => {
                    let mut body = Map::new();
                    if let Some(n) = name {
                        body.insert("name".into(), json!(n));
                    }
                    if let Some(st) = state {
                        let v = st.to_possible_value().expect("no skipped values");
                        body.insert("state".into(), json!(v.get_name()));
                    }
                    dates.add_to(&mut body);
                    if body.is_empty() {
                        anyhow::bail!(
                            "nothing to change: pass --name, --state, --start, --end or --goal"
                        );
                    }
                    // POST is a partial update; PUT would clear the rest.
                    ApiRequest::post(p(&format!("/sprint/{}", seg(id))))
                        .json(Value::Object(body))
                        .guard(sprint(id))
                }
                SprintCmd::Delete { id } => {
                    ApiRequest::delete(p(&format!("/sprint/{}", seg(id)))).guard(sprint(id))
                }
                SprintCmd::MoveIssues { id, issues } => {
                    ApiRequest::post(p(&format!("/sprint/{}/issue", seg(id))))
                        .json(json!({ "issues": issues }))
                        .guard(issues_guard(Some(sprint(id)), issues))
                }
            },
            AgileCommand::Backlog(BacklogCmd::Move { issues }) => {
                ApiRequest::post(p("/backlog/issue"))
                    .json(json!({ "issues": issues }))
                    .guard(issues_guard(None, issues))
            }
            AgileCommand::Epic(cmd) => match cmd {
                EpicCmd::Get { id } => {
                    ApiRequest::get(p(&format!("/epic/{}", seg(id)))).guard(epic(id))
                }
                EpicCmd::Issues { id, filter, page } => issues(
                    p(&format!("/epic/{}/issue", seg(id))),
                    epic(id),
                    filter,
                    page,
                ),
                EpicCmd::MoveIssues { id, issues } => {
                    ApiRequest::post(p(&format!("/epic/{}/issue", seg(id))))
                        .json(json!({ "issues": issues }))
                        .guard(issues_guard(Some(epic(id)), issues))
                }
                EpicCmd::RemoveIssues { issues } => ApiRequest::post(p("/epic/none/issue"))
                    .json(json!({ "issues": issues }))
                    .guard(issues_guard(None, issues)),
            },
            AgileCommand::Raw(raw) => return raw.to_request(),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::cli::Cli;
    use crate::request::{ApiRequest, Guard};
    use clap::Parser;

    fn req(args: &[&str]) -> ApiRequest {
        let mut argv = vec!["atlassian", "agile"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).unwrap().to_request().unwrap()
    }

    #[test]
    fn board_list_filters() {
        let r = req(&[
            "board",
            "list",
            "--type",
            "scrum",
            "--project",
            "ABC",
            "--limit",
            "10",
        ]);
        assert_eq!(r.path, "/rest/agile/1.0/board");
        assert_eq!(
            r.first_query(),
            vec![
                ("type".into(), "scrum".into()),
                ("projectKeyOrId".into(), "ABC".into()),
                ("maxResults".into(), "10".into()),
            ]
        );
    }

    #[test]
    fn board_sub_resources() {
        assert_eq!(
            req(&["board", "sprints", "7"]).path,
            "/rest/agile/1.0/board/7/sprint"
        );
        assert_eq!(
            req(&["board", "backlog", "7"]).path,
            "/rest/agile/1.0/board/7/backlog"
        );
        assert_eq!(
            req(&["board", "epics", "7"]).path,
            "/rest/agile/1.0/board/7/epic"
        );
        assert_eq!(
            req(&["board", "configuration", "7"]).path,
            "/rest/agile/1.0/board/7/configuration"
        );
    }

    #[test]
    fn jql_filter_is_gone() {
        assert!(
            Cli::try_parse_from(["atlassian", "agile", "sprint", "issues", "1", "--jql", "x"])
                .is_err()
        );
    }

    #[test]
    fn sprint_and_epic_issues() {
        let r = req(&["sprint", "issues", "12", "--fields", "summary"]);
        assert_eq!(r.path, "/rest/agile/1.0/sprint/12/issue");
        assert_eq!(r.query, vec![("fields".into(), "summary".into())]);
        assert_eq!(
            r.guard,
            Guard::AgileIssues(Box::new(Guard::AgileSprint("12".into())))
        );
        assert_eq!(
            req(&["epic", "issues", "ABC-1"]).path,
            "/rest/agile/1.0/epic/ABC-1/issue"
        );
    }

    #[test]
    fn jira_software_alias() {
        let r = Cli::try_parse_from(["atlassian", "jira-software", "board", "get", "1"])
            .unwrap()
            .to_request()
            .unwrap();
        assert_eq!(r.path, "/rest/agile/1.0/board/1");
    }
}
