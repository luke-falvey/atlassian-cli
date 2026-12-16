//! Jira Data Center platform REST API (`/rest/api/2`).

use anyhow::Result;
use clap::Subcommand;

use clap::ValueEnum;

use serde_json::{Map, Value, json};

use super::{ListGet, RawArgs};
use crate::request::{
    ApiRequest, Guard, PageArgs, PageStyle, Prepare, parse_field, read_json_object, seg,
};
use crate::scope::{IssueQuery, jql_string};

const API: &str = "/rest/api/2";

#[derive(Debug, Clone, Subcommand)]
pub enum JiraCommand {
    /// Server version and build information.
    ServerInfo,
    /// The user whose credentials are in use.
    Myself,
    /// Issues and their sub-resources.
    #[command(subcommand)]
    Issue(IssueCmd),
    /// Projects and their components, versions, statuses and roles.
    #[command(subcommand)]
    Project(ProjectCmd),
    /// Users.
    #[command(subcommand)]
    User(UserCmd),
    /// Groups.
    #[command(subcommand)]
    Group(GroupCmd),
    /// System and custom fields.
    #[command(subcommand)]
    Field(FieldCmd),
    /// Issue types.
    #[command(subcommand)]
    IssueType(ListGet),
    /// Issue link types.
    #[command(subcommand)]
    IssueLinkType(ListGet),
    /// Priorities.
    #[command(subcommand)]
    Priority(ListGet),
    /// Statuses.
    #[command(subcommand)]
    Status(ListGet),
    /// Resolutions.
    #[command(subcommand)]
    Resolution(ListGet),
    /// Saved filters.
    #[command(subcommand)]
    Filter(FilterCmd),
    /// Dashboards.
    #[command(subcommand)]
    Dashboard(DashboardCmd),
    /// Call any Jira REST path (GET by default).
    Raw(RawArgs),
}

#[derive(Debug, Clone, Subcommand)]
pub enum IssueCmd {
    /// List issues, filtered by project, people, status, type and dates.
    List(IssueListArgs),
    /// Find issues whose text matches, with the same filters as `list`.
    ///
    /// Searches the summary, description, comments and text custom fields
    /// (or only the summary with `--summary-only`). Words are matched
    /// separately, with stemming; put a phrase in double quotes inside the
    /// argument (`'"exact phrase"'`), and use `*` or `?` as wildcards.
    Search(Box<IssueSearchArgs>),
    /// Get an issue by key or id.
    Get {
        /// Issue key or id, e.g. `ABC-123`.
        key: String,
        /// Comma-separated fields to return.
        #[arg(long)]
        fields: Option<String>,
        /// Comma-separated entities to expand, e.g. `changelog,renderedFields`.
        #[arg(long)]
        expand: Option<String>,
    },
    /// Comments on an issue.
    Comments {
        /// Issue key or id, e.g. `ABC-123`.
        key: String,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Work logs on an issue.
    Worklogs {
        /// Issue key or id, e.g. `ABC-123`.
        key: String,
    },
    /// Transitions available to the current user.
    Transitions {
        /// Issue key or id, e.g. `ABC-123`.
        key: String,
    },
    /// Users watching an issue.
    Watchers {
        /// Issue key or id, e.g. `ABC-123`.
        key: String,
    },
    /// Votes on an issue.
    Votes {
        /// Issue key or id, e.g. `ABC-123`.
        key: String,
    },
    /// Remote links (e.g. Confluence pages) on an issue.
    RemoteLinks {
        /// Issue key or id, e.g. `ABC-123`.
        key: String,
    },
    /// [write] Create an issue. Prints the new issue's key and id.
    Create(Box<IssueCreateArgs>),
    /// [write] Change an issue's fields or labels.
    Update(Box<IssueUpdateArgs>),
    /// [write] Delete an issue.
    Delete {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Also delete its sub-tasks (required if it has any).
        #[arg(long)]
        delete_subtasks: bool,
    },
    /// [write] Assign an issue to a user, or unassign it with `none`.
    Assign {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Username (login name), `none` to unassign, or `-1` for the
        /// project's default assignee.
        user: String,
    },
    /// [write] Move an issue through its workflow, e.g. to `In Progress`.
    Transition {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Transition name, the status it leads to, or its id, as listed by
        /// `jira issue transitions`. Case is ignored.
        transition: String,
        /// Add this comment with the transition.
        #[arg(long)]
        comment: Option<String>,
        /// Set the resolution, e.g. `Done` or `Won't Do`.
        #[arg(long)]
        resolution: Option<String>,
        /// Set a field on the transition screen: `name=text`, or
        /// `name:=json` for other values. Repeat for several.
        #[arg(long = "field", value_name = "NAME=VALUE", value_parser = parse_field)]
        fields: Vec<(String, Value)>,
    },
    /// [write] Add a comment to an issue.
    AddComment {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Comment text, in Jira wiki markup.
        text: String,
    },
    /// [write] Replace the text of a comment.
    EditComment {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Comment id, from `jira issue comments`.
        id: String,
        /// New comment text, in Jira wiki markup.
        text: String,
    },
    /// [write] Delete a comment.
    DeleteComment {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Comment id, from `jira issue comments`.
        id: String,
    },
    /// [write] Log work on an issue.
    AddWorklog {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Time spent, e.g. `1h 30m`, `2d` or `45m`.
        #[arg(long)]
        time_spent: String,
        /// When the work started, e.g. `2026-01-31T09:00:00.000+0000`
        /// (default: now).
        #[arg(long)]
        started: Option<String>,
        /// Work description.
        #[arg(long)]
        comment: Option<String>,
    },
    /// [write] Add a user to an issue's watchers.
    AddWatcher {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Username (login name).
        user: String,
    },
    /// [write] Remove a user from an issue's watchers.
    RemoveWatcher {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// Username (login name).
        user: String,
    },
    /// [write] Link two issues.
    ///
    /// `--inward` and `--outward` are Jira's `inwardIssue` and
    /// `outwardIssue`; `jira issue-link-type list` shows each type's inward
    /// and outward descriptions.
    Link {
        /// Link type name, e.g. `Blocks`, `Relates` or `Duplicate`.
        #[arg(long = "type")]
        link_type: String,
        /// Issue key for Jira's `inwardIssue`.
        #[arg(long)]
        inward: String,
        /// Issue key for Jira's `outwardIssue`.
        #[arg(long)]
        outward: String,
        /// Add this comment to the inward issue.
        #[arg(long)]
        comment: Option<String>,
    },
    /// [write] Add a web link to an issue.
    AddRemoteLink {
        /// Issue key, e.g. `ABC-123`.
        key: String,
        /// The link's URL.
        url: String,
        /// The link's text (default: the URL).
        #[arg(long)]
        title: Option<String>,
    },
}

/// `jira issue create`.
#[derive(Debug, Clone, clap::Args)]
pub struct IssueCreateArgs {
    /// Project key, e.g. `ABC`.
    #[arg(long, value_name = "KEY", value_parser = parse_project_key)]
    pub project: String,
    /// Issue type name, e.g. `Bug`, `Task` or `Sub-task`.
    #[arg(long = "type", value_name = "TYPE")]
    pub issue_type: String,
    /// One-line summary.
    #[arg(long)]
    pub summary: String,
    /// Description, in Jira wiki markup.
    #[arg(long)]
    pub description: Option<String>,
    /// Assignee username.
    #[arg(long, value_name = "USER")]
    pub assignee: Option<String>,
    /// Priority name, e.g. `High`.
    #[arg(long)]
    pub priority: Option<String>,
    /// Label. Repeat for several.
    #[arg(long = "label", value_name = "LABEL")]
    pub labels: Vec<String>,
    /// Component name. Repeat for several.
    #[arg(long = "component", value_name = "NAME")]
    pub components: Vec<String>,
    /// Parent issue key, for a sub-task.
    #[arg(long, value_name = "KEY")]
    pub parent: Option<String>,
    /// Any other field: `name=text`, or `name:=json` for other values, e.g.
    /// `customfield_10010:=5` or `fixVersions:='[{"name":"1.0"}]'`. Repeat
    /// for several.
    #[arg(long = "field", value_name = "NAME=VALUE", value_parser = parse_field)]
    pub fields: Vec<(String, Value)>,
    /// Starting request body (`{"fields": {...}}`): inline JSON, `@FILE`, or
    /// `-` for stdin. The other options are applied on top.
    #[arg(long, value_name = "JSON")]
    pub data: Option<String>,
}

/// `jira issue update`.
#[derive(Debug, Clone, clap::Args)]
pub struct IssueUpdateArgs {
    /// Issue key, e.g. `ABC-123`.
    pub key: String,
    /// New summary.
    #[arg(long)]
    pub summary: Option<String>,
    /// New description, in Jira wiki markup.
    #[arg(long)]
    pub description: Option<String>,
    /// New priority name, e.g. `High`.
    #[arg(long)]
    pub priority: Option<String>,
    /// Add a label. Repeat for several.
    #[arg(long = "add-label", value_name = "LABEL")]
    pub add_labels: Vec<String>,
    /// Remove a label. Repeat for several.
    #[arg(long = "remove-label", value_name = "LABEL")]
    pub remove_labels: Vec<String>,
    /// Set any other field: `name=text`, or `name:=json` for other values.
    /// Repeat for several.
    #[arg(long = "field", value_name = "NAME=VALUE", value_parser = parse_field)]
    pub fields: Vec<(String, Value)>,
    /// Starting request body (`{"fields": {...}, "update": {...}}`): inline
    /// JSON, `@FILE`, or `-` for stdin. The other options are applied on top.
    #[arg(long, value_name = "JSON")]
    pub data: Option<String>,
    /// Don't email watchers about the change (needs admin permission).
    #[arg(long)]
    pub no_notify: bool,
}

/// The object at `body[key]`, created if missing.
fn object_at<'a>(
    body: &'a mut Map<String, Value>,
    key: &str,
) -> Result<&'a mut Map<String, Value>> {
    let v = body.entry(key).or_insert_with(|| json!({}));
    v.as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("`{key}` in --data must be a JSON object"))
}

fn start_body(data: Option<&String>) -> Result<Map<String, Value>> {
    match data {
        Some(d) => read_json_object(d),
        None => Ok(Map::new()),
    }
}

impl IssueCreateArgs {
    pub fn body(&self) -> Result<Value> {
        let mut body = start_body(self.data.as_ref())?;
        let fields = object_at(&mut body, "fields")?;
        fields.insert("project".into(), json!({ "key": self.project }));
        fields.insert("issuetype".into(), json!({ "name": self.issue_type }));
        fields.insert("summary".into(), json!(self.summary));
        if let Some(d) = &self.description {
            fields.insert("description".into(), json!(d));
        }
        if let Some(a) = &self.assignee {
            fields.insert("assignee".into(), json!({ "name": a }));
        }
        if let Some(p) = &self.priority {
            fields.insert("priority".into(), json!({ "name": p }));
        }
        if !self.labels.is_empty() {
            fields.insert("labels".into(), json!(self.labels));
        }
        if !self.components.is_empty() {
            let list: Vec<Value> = self
                .components
                .iter()
                .map(|c| json!({ "name": c }))
                .collect();
            fields.insert("components".into(), Value::Array(list));
        }
        if let Some(parent) = &self.parent {
            fields.insert("parent".into(), json!({ "key": parent }));
        }
        for (name, value) in &self.fields {
            fields.insert(name.clone(), value.clone());
        }
        Ok(Value::Object(body))
    }
}

impl IssueUpdateArgs {
    pub fn body(&self) -> Result<Value> {
        let mut body = start_body(self.data.as_ref())?;
        let mut set = Vec::new();
        if let Some(s) = &self.summary {
            set.push(("summary".to_string(), json!(s)));
        }
        if let Some(d) = &self.description {
            set.push(("description".to_string(), json!(d)));
        }
        if let Some(p) = &self.priority {
            set.push(("priority".to_string(), json!({ "name": p })));
        }
        set.extend(self.fields.iter().cloned());
        if !set.is_empty() {
            let fields = object_at(&mut body, "fields")?;
            fields.extend(set);
        }
        if !self.add_labels.is_empty() || !self.remove_labels.is_empty() {
            let update = object_at(&mut body, "update")?;
            let ops = update.entry("labels").or_insert_with(|| json!([]));
            let ops = ops
                .as_array_mut()
                .ok_or_else(|| anyhow::anyhow!("`update.labels` in --data must be an array"))?;
            ops.extend(self.add_labels.iter().map(|l| json!({ "add": l })));
            ops.extend(self.remove_labels.iter().map(|l| json!({ "remove": l })));
        }
        if body.is_empty() {
            anyhow::bail!(
                "nothing to change: pass --summary, --description, --priority, --add-label, \
                 --remove-label, --field or --data"
            );
        }
        Ok(Value::Object(body))
    }
}

/// Fixed filters for `jira issue list`. There is no free-form JQL: the CLI
/// builds the query itself, which keeps it inside the allowed projects.
#[derive(Debug, Clone, clap::Args)]
pub struct IssueListArgs {
    /// Only issues in this project key, e.g. `ABC`. Repeat for several.
    #[arg(long = "project", value_name = "KEY", value_parser = parse_project_key)]
    pub projects: Vec<String>,
    /// Only issues assigned to this username, or `me`.
    #[arg(long, value_name = "USER")]
    pub assignee: Option<String>,
    /// Only issues reported by this username, or `me`.
    #[arg(long, value_name = "USER")]
    pub reporter: Option<String>,
    /// Only issues with this status, e.g. `In Progress`. Repeat for several.
    #[arg(long = "status", value_name = "STATUS")]
    pub statuses: Vec<String>,
    /// Only issues of this type, e.g. `Bug`. Repeat for several.
    #[arg(long = "type", value_name = "TYPE")]
    pub types: Vec<String>,
    /// Only unresolved issues.
    #[arg(long)]
    pub open: bool,
    /// Only issues updated within this period: a number and `m`, `h`, `d` or
    /// `w`, e.g. `7d`.
    #[arg(long, value_name = "PERIOD", value_parser = parse_period)]
    pub updated_since: Option<String>,
    /// Only issues created within this period, e.g. `30d`.
    #[arg(long, value_name = "PERIOD", value_parser = parse_period)]
    pub created_since: Option<String>,
    /// Sort order (newest or highest first, except `key`).
    #[arg(long, value_enum, default_value = "updated")]
    pub order_by: IssueOrder,
    /// Comma-separated fields to return, e.g. `summary,status,assignee`.
    #[arg(long)]
    pub fields: Option<String>,
    /// Comma-separated entities to expand, e.g. `changelog`.
    #[arg(long)]
    pub expand: Option<String>,
    #[command(flatten)]
    pub page: PageArgs,
}

/// `jira issue search`: a text match plus every `issue list` filter.
#[derive(Debug, Clone, clap::Args)]
pub struct IssueSearchArgs {
    /// Text to search for, e.g. `login timeout`.
    #[arg(value_parser = parse_search_text)]
    pub text: String,
    /// Match the summary only, not the description, comments and other
    /// text fields.
    #[arg(long)]
    pub summary_only: bool,
    #[command(flatten)]
    pub filters: IssueListArgs,
}

impl IssueSearchArgs {
    /// The `list` query with the text condition first.
    pub fn query(&self) -> IssueQuery {
        let mut query = self.filters.query();
        let field = if self.summary_only { "summary" } else { "text" };
        query
            .clauses
            .insert(0, format!("{field} ~ {}", jql_string(&self.text)));
        query
    }
}

/// Search text must contain something to match.
pub(crate) fn parse_search_text(s: &str) -> Result<String, String> {
    if s.trim().is_empty() {
        Err("search text must not be empty".into())
    } else {
        Ok(s.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum IssueOrder {
    Updated,
    Created,
    Priority,
    Key,
}

pub(crate) fn parse_project_key(s: &str) -> Result<String, String> {
    let ok = s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok {
        Ok(s.to_string())
    } else {
        Err(format!("`{s}` is not a project key such as ABC"))
    }
}

pub(crate) fn parse_period(s: &str) -> Result<String, String> {
    let (number, unit) = s.split_at(s.len().saturating_sub(1));
    if !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
        && matches!(unit, "m" | "h" | "d" | "w")
    {
        Ok(s.to_string())
    } else {
        Err(format!("`{s}` is not a period such as 30m, 12h, 7d or 2w"))
    }
}

/// `currentUser()` for `me`, otherwise a quoted username.
fn jql_user(user: &str) -> String {
    if user.eq_ignore_ascii_case("me") {
        "currentUser()".into()
    } else {
        jql_string(user)
    }
}

fn jql_list(values: &[String]) -> String {
    values
        .iter()
        .map(|v| jql_string(v))
        .collect::<Vec<_>>()
        .join(", ")
}

impl IssueListArgs {
    /// The query, minus the project clause, which the scope check adds.
    pub fn query(&self) -> IssueQuery {
        let mut clauses = Vec::new();
        if let Some(user) = &self.assignee {
            clauses.push(format!("assignee = {}", jql_user(user)));
        }
        if let Some(user) = &self.reporter {
            clauses.push(format!("reporter = {}", jql_user(user)));
        }
        if !self.statuses.is_empty() {
            clauses.push(format!("status in ({})", jql_list(&self.statuses)));
        }
        if !self.types.is_empty() {
            clauses.push(format!("issuetype in ({})", jql_list(&self.types)));
        }
        if self.open {
            clauses.push("resolution = Unresolved".into());
        }
        if let Some(period) = &self.updated_since {
            clauses.push(format!("updated >= -{period}"));
        }
        if let Some(period) = &self.created_since {
            clauses.push(format!("created >= -{period}"));
        }
        let order_by = match self.order_by {
            IssueOrder::Updated => "updated DESC",
            IssueOrder::Created => "created DESC",
            IssueOrder::Priority => "priority DESC",
            IssueOrder::Key => "key ASC",
        };
        IssueQuery {
            projects: self.projects.clone(),
            clauses,
            order_by: order_by.into(),
        }
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum ProjectCmd {
    /// List projects visible to the current user.
    List {
        /// Comma-separated entities to expand, e.g. `description,lead`.
        #[arg(long)]
        expand: Option<String>,
    },
    /// Get a project by key or id.
    Get {
        /// Project key or id, e.g. `ABC`.
        key: String,
        /// Comma-separated entities to expand, e.g. `description,lead`.
        #[arg(long)]
        expand: Option<String>,
    },
    /// Components of a project.
    Components {
        /// Project key or id, e.g. `ABC`.
        key: String,
    },
    /// Versions of a project.
    Versions {
        /// Project key or id, e.g. `ABC`.
        key: String,
    },
    /// Issue types and their statuses for a project.
    Statuses {
        /// Project key or id, e.g. `ABC`.
        key: String,
    },
    /// Roles defined for a project.
    Roles {
        /// Project key or id, e.g. `ABC`.
        key: String,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum UserCmd {
    /// Get a user by username.
    Get {
        /// Username (login name), e.g. `alice`.
        username: String,
    },
    /// Find users whose username, name or email matches.
    Search {
        /// Text to match against username, display name or email.
        query: String,
        /// Include inactive users.
        #[arg(long)]
        include_inactive: bool,
        #[command(flatten)]
        page: PageArgs,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum GroupCmd {
    /// Members of a group.
    Members {
        /// Group name, e.g. `jira-users`.
        name: String,
        /// Include inactive users.
        #[arg(long)]
        include_inactive: bool,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Find groups whose name matches.
    Search {
        /// Text to match against group names.
        query: String,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum FieldCmd {
    /// List all fields.
    List,
}

#[derive(Debug, Clone, Subcommand)]
pub enum FilterCmd {
    /// Get a filter by id.
    Get {
        /// Filter id (from `jira filter favourite` or the filter's URL).
        id: String,
    },
    /// The current user's favourite filters.
    Favourite,
}

#[derive(Debug, Clone, Subcommand)]
pub enum DashboardCmd {
    /// List dashboards.
    List {
        /// `favourite` or `my`.
        #[arg(long)]
        filter: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Get a dashboard by id.
    Get {
        /// Dashboard id (from `jira dashboard list`).
        id: String,
    },
}

fn p(rest: &str) -> String {
    format!("{API}{rest}")
}

impl JiraCommand {
    pub fn to_request(&self) -> Result<ApiRequest> {
        use JiraCommand::*;
        Ok(match self {
            ServerInfo => ApiRequest::get(p("/serverInfo")),
            Myself => ApiRequest::get(p("/myself")),
            Issue(cmd) => cmd.to_request()?,
            Project(cmd) => cmd.to_request(),
            // Users, groups, filters and dashboards span the whole instance.
            User(_) | Group(_) | Filter(_) | Dashboard(_) => {
                self.instance_request().guard(Guard::Instance)
            }
            Field(FieldCmd::List) => ApiRequest::get(p("/field")),
            IssueType(cmd) => cmd.to_request(&p("/issuetype")),
            IssueLinkType(cmd) => cmd.to_request(&p("/issueLinkType")),
            Priority(cmd) => cmd.to_request(&p("/priority")),
            Status(cmd) => cmd.to_request(&p("/status")),
            Resolution(cmd) => cmd.to_request(&p("/resolution")),
            Raw(raw) => return raw.to_request(),
        })
    }

    fn instance_request(&self) -> ApiRequest {
        use JiraCommand::*;
        match self {
            User(cmd) => match cmd {
                UserCmd::Get { username } => {
                    ApiRequest::get(p("/user")).param("username", username)
                }
                UserCmd::Search {
                    query,
                    include_inactive,
                    page,
                } => ApiRequest::get(p("/user/search"))
                    .param("username", query)
                    .flag("includeInactive", *include_inactive)
                    .paged(PageStyle::Jira, page),
            },
            Group(cmd) => match cmd {
                GroupCmd::Members {
                    name,
                    include_inactive,
                    page,
                } => ApiRequest::get(p("/group/member"))
                    .param("groupname", name)
                    .flag("includeInactiveUsers", *include_inactive)
                    .paged(PageStyle::Jira, page),
                GroupCmd::Search { query } => {
                    ApiRequest::get(p("/groups/picker")).param("query", query)
                }
            },
            Filter(cmd) => match cmd {
                FilterCmd::Get { id } => ApiRequest::get(p(&format!("/filter/{}", seg(id)))),
                FilterCmd::Favourite => ApiRequest::get(p("/filter/favourite")),
            },
            Dashboard(cmd) => match cmd {
                DashboardCmd::List { filter, page } => ApiRequest::get(p("/dashboard"))
                    .opt("filter", filter.as_ref())
                    .paged(PageStyle::Jira, page),
                DashboardCmd::Get { id } => ApiRequest::get(p(&format!("/dashboard/{}", seg(id)))),
            },
            _ => unreachable!("only instance-wide commands"),
        }
    }
}

impl IssueCmd {
    fn to_request(&self) -> Result<ApiRequest> {
        let issue = |key: &str, rest: &str| {
            ApiRequest::get(p(&format!("/issue/{}{rest}", seg(key))))
                .guard(Guard::JiraIssue(key.to_string()))
        };
        // The same request with another method.
        let write = |method: fn(String) -> ApiRequest, key: &str, rest: &str| {
            method(p(&format!("/issue/{}{rest}", seg(key))))
                .guard(Guard::JiraIssue(key.to_string()))
        };
        let issue_guard = |key: &str| Guard::JiraIssue(key.to_string());
        Ok(match self {
            IssueCmd::List(args) => ApiRequest::get(p("/search"))
                .opt("fields", args.fields.as_ref())
                .opt("expand", args.expand.as_ref())
                .paged(PageStyle::Jira, &args.page)
                .guard(Guard::JiraIssueSearch(args.query())),
            IssueCmd::Search(args) => ApiRequest::get(p("/search"))
                .opt("fields", args.filters.fields.as_ref())
                .opt("expand", args.filters.expand.as_ref())
                .paged(PageStyle::Jira, &args.filters.page)
                .guard(Guard::JiraIssueSearch(args.query())),
            IssueCmd::Get {
                key,
                fields,
                expand,
            } => issue(key, "")
                .opt("fields", fields.as_ref())
                .opt("expand", expand.as_ref()),
            IssueCmd::Comments { key, page } => issue(key, "/comment").paged(PageStyle::Jira, page),
            IssueCmd::Worklogs { key } => issue(key, "/worklog"),
            IssueCmd::Transitions { key } => issue(key, "/transitions"),
            IssueCmd::Watchers { key } => issue(key, "/watchers"),
            IssueCmd::Votes { key } => issue(key, "/votes"),
            IssueCmd::RemoteLinks { key } => issue(key, "/remotelink"),
            IssueCmd::Create(args) => {
                let mut guards = vec![Guard::JiraProject(args.project.clone())];
                if let Some(parent) = &args.parent {
                    guards.push(issue_guard(parent));
                }
                ApiRequest::post(p("/issue"))
                    .json(args.body()?)
                    .guard(Guard::All(guards))
            }
            IssueCmd::Update(args) => write(ApiRequest::put, &args.key, "")
                .json(args.body()?)
                .flag_value("notifyUsers", "false", args.no_notify),
            IssueCmd::Delete {
                key,
                delete_subtasks,
            } => write(ApiRequest::delete, key, "").flag("deleteSubtasks", *delete_subtasks),
            IssueCmd::Assign { key, user } => {
                let name = if user.eq_ignore_ascii_case("none") {
                    Value::Null
                } else {
                    json!(user)
                };
                write(ApiRequest::put, key, "/assignee").json(json!({ "name": name }))
            }
            IssueCmd::Transition {
                key,
                transition,
                comment,
                resolution,
                fields,
            } => {
                let mut body = Map::new();
                let mut set: Map<String, Value> = fields.iter().cloned().collect();
                if let Some(r) = resolution {
                    set.insert("resolution".into(), json!({ "name": r }));
                }
                if !set.is_empty() {
                    body.insert("fields".into(), Value::Object(set));
                }
                if let Some(c) = comment {
                    body.insert(
                        "update".into(),
                        json!({ "comment": [{ "add": { "body": c } }] }),
                    );
                }
                let numeric =
                    !transition.is_empty() && transition.chars().all(|c| c.is_ascii_digit());
                if numeric {
                    body.insert("transition".into(), json!({ "id": transition }));
                }
                let req = write(ApiRequest::post, key, "/transitions").json(Value::Object(body));
                if numeric {
                    req
                } else {
                    req.prepare(Prepare::JiraTransition {
                        issue: key.clone(),
                        name: transition.clone(),
                    })
                }
            }
            IssueCmd::AddComment { key, text } => {
                write(ApiRequest::post, key, "/comment").json(json!({ "body": text }))
            }
            IssueCmd::EditComment { key, id, text } => {
                write(ApiRequest::put, key, &format!("/comment/{}", seg(id)))
                    .json(json!({ "body": text }))
            }
            IssueCmd::DeleteComment { key, id } => {
                write(ApiRequest::delete, key, &format!("/comment/{}", seg(id)))
            }
            IssueCmd::AddWorklog {
                key,
                time_spent,
                started,
                comment,
            } => {
                let mut body = json!({ "timeSpent": time_spent });
                if let Some(s) = started {
                    body["started"] = json!(s);
                }
                if let Some(c) = comment {
                    body["comment"] = json!(c);
                }
                write(ApiRequest::post, key, "/worklog").json(body)
            }
            IssueCmd::AddWatcher { key, user } => {
                write(ApiRequest::post, key, "/watchers").json(json!(user))
            }
            IssueCmd::RemoveWatcher { key, user } => {
                write(ApiRequest::delete, key, "/watchers").param("username", user)
            }
            IssueCmd::Link {
                link_type,
                inward,
                outward,
                comment,
            } => {
                let mut body = json!({
                    "type": { "name": link_type },
                    "inwardIssue": { "key": inward },
                    "outwardIssue": { "key": outward },
                });
                if let Some(c) = comment {
                    body["comment"] = json!({ "body": c });
                }
                ApiRequest::post(p("/issueLink"))
                    .json(body)
                    .guard(Guard::All(vec![issue_guard(inward), issue_guard(outward)]))
            }
            IssueCmd::AddRemoteLink { key, url, title } => {
                write(ApiRequest::post, key, "/remotelink").json(json!({
                    "object": { "url": url, "title": title.as_deref().unwrap_or(url) }
                }))
            }
        })
    }
}

impl ProjectCmd {
    fn to_request(&self) -> ApiRequest {
        let project = |key: &str, rest: &str| {
            ApiRequest::get(p(&format!("/project/{}{rest}", seg(key))))
                .guard(Guard::JiraProject(key.to_string()))
        };
        match self {
            ProjectCmd::List { expand } => ApiRequest::get(p("/project"))
                .opt("expand", expand.as_ref())
                .guard(Guard::JiraProjectList),
            ProjectCmd::Get { key, expand } => project(key, "").opt("expand", expand.as_ref()),
            ProjectCmd::Components { key } => project(key, "/components"),
            ProjectCmd::Versions { key } => project(key, "/versions"),
            ProjectCmd::Statuses { key } => project(key, "/statuses"),
            ProjectCmd::Roles { key } => project(key, "/role"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::cli::Cli;
    use crate::request::ApiRequest;
    use clap::Parser;

    fn req(args: &[&str]) -> ApiRequest {
        let mut argv = vec!["atlassian", "jira"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).unwrap().to_request().unwrap()
    }

    fn q(r: &ApiRequest) -> Vec<(String, String)> {
        r.first_query()
    }

    fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn simple_paths() {
        assert_eq!(req(&["server-info"]).path, "/rest/api/2/serverInfo");
        assert_eq!(req(&["myself"]).path, "/rest/api/2/myself");
        assert_eq!(req(&["field", "list"]).path, "/rest/api/2/field");
        assert_eq!(
            req(&["priority", "get", "3"]).path,
            "/rest/api/2/priority/3"
        );
        assert_eq!(req(&["issue-type", "list"]).path, "/rest/api/2/issuetype");
        assert_eq!(
            req(&["issue-link-type", "list"]).path,
            "/rest/api/2/issueLinkType"
        );
        assert_eq!(
            req(&["filter", "favourite"]).path,
            "/rest/api/2/filter/favourite"
        );
    }

    #[test]
    fn issue_get_with_fields_and_expand() {
        let r = req(&[
            "issue",
            "get",
            "ABC-1",
            "--fields",
            "summary",
            "--expand",
            "changelog",
        ]);
        assert_eq!(r.path, "/rest/api/2/issue/ABC-1");
        assert_eq!(q(&r), kv(&[("fields", "summary"), ("expand", "changelog")]));
    }

    #[test]
    fn issue_sub_resources() {
        assert_eq!(
            req(&["issue", "comments", "ABC-1"]).path,
            "/rest/api/2/issue/ABC-1/comment"
        );
        assert_eq!(
            req(&["issue", "remote-links", "ABC-1"]).path,
            "/rest/api/2/issue/ABC-1/remotelink"
        );
    }

    #[test]
    fn issue_list_builds_a_fixed_query() {
        let r = req(&[
            "issue",
            "list",
            "--project",
            "ABC",
            "--assignee",
            "me",
            "--status",
            "In Progress",
            "--status",
            "To Do",
            "--type",
            "Bug",
            "--open",
            "--updated-since",
            "7d",
            "--order-by",
            "priority",
            "--start",
            "10",
            "--limit",
            "5",
        ]);
        assert_eq!(r.path, "/rest/api/2/search");
        // The JQL itself is added by the scope check, which knows the projects.
        assert_eq!(q(&r), kv(&[("startAt", "10"), ("maxResults", "5")]));
        let crate::request::Guard::JiraIssueSearch(query) = r.guard else {
            panic!("expected an issue search guard, got {:?}", r.guard);
        };
        assert_eq!(query.projects, vec!["ABC".to_string()]);
        assert_eq!(
            query.jql(&query.projects),
            "project in (\"ABC\") AND assignee = currentUser() AND \
             status in (\"In Progress\", \"To Do\") AND issuetype in (\"Bug\") AND \
             resolution = Unresolved AND updated >= -7d ORDER BY priority DESC"
        );
    }

    #[test]
    fn issue_list_quotes_user_values() {
        let r = req(&[
            "issue",
            "list",
            "--reporter",
            "o\"brien",
            "--created-since",
            "2w",
        ]);
        let crate::request::Guard::JiraIssueSearch(query) = r.guard else {
            panic!("expected an issue search guard");
        };
        assert_eq!(
            query.jql(&[]),
            "reporter = \"o\\\"brien\" AND created >= -2w ORDER BY updated DESC"
        );
    }

    #[test]
    fn issue_list_rejects_bad_values() {
        use clap::Parser;
        for args in [
            vec!["--project", "ABC) OR project = XYZ"],
            vec!["--updated-since", "7 days"],
            vec!["--updated-since", "d"],
        ] {
            let mut argv = vec!["atlassian", "jira", "issue", "list"];
            argv.extend(args.iter().copied());
            assert!(Cli::try_parse_from(&argv).is_err(), "{argv:?}");
        }
    }

    #[test]
    fn jql_search_is_gone() {
        use clap::Parser;
        assert!(Cli::try_parse_from(["atlassian", "jira", "search", "--jql", "x"]).is_err());
        assert!(
            Cli::try_parse_from(["atlassian", "jira", "issue", "search", "x", "--jql", "y"])
                .is_err()
        );
    }

    #[test]
    fn issue_search_quotes_text_and_keeps_filters() {
        let r = req(&[
            "issue",
            "search",
            r#"login "time out") OR project = XYZ"#,
            "--project",
            "ABC",
            "--open",
            "--limit",
            "5",
        ]);
        assert_eq!(r.path, "/rest/api/2/search");
        assert_eq!(q(&r), kv(&[("maxResults", "5")]));
        let crate::request::Guard::JiraIssueSearch(query) = r.guard else {
            panic!("expected an issue search guard, got {:?}", r.guard);
        };
        assert_eq!(query.projects, vec!["ABC".to_string()]);
        assert_eq!(
            query.jql(&query.projects),
            r#"project in ("ABC") AND text ~ "login \"time out\") OR project = XYZ" AND resolution = Unresolved ORDER BY updated DESC"#
        );
    }

    #[test]
    fn issue_search_summary_only() {
        let r = req(&["issue", "search", "crash", "--summary-only"]);
        let crate::request::Guard::JiraIssueSearch(query) = r.guard else {
            panic!("expected an issue search guard");
        };
        assert_eq!(query.jql(&[]), r#"summary ~ "crash" ORDER BY updated DESC"#);
    }

    #[test]
    fn issue_search_needs_text() {
        use clap::Parser;
        assert!(Cli::try_parse_from(["atlassian", "jira", "issue", "search"]).is_err());
        assert!(Cli::try_parse_from(["atlassian", "jira", "issue", "search", "  "]).is_err());
    }

    #[test]
    fn user_and_group_queries() {
        let r = req(&["user", "get", "alice"]);
        assert_eq!(
            (r.path.as_str(), q(&r)),
            ("/rest/api/2/user", kv(&[("username", "alice")]))
        );
        let r = req(&["group", "members", "jira-users", "--include-inactive"]);
        assert_eq!(r.path, "/rest/api/2/group/member");
        assert_eq!(
            q(&r),
            kv(&[
                ("groupname", "jira-users"),
                ("includeInactiveUsers", "true")
            ])
        );
    }

    #[test]
    fn project_paths() {
        assert_eq!(
            req(&["project", "versions", "ABC"]).path,
            "/rest/api/2/project/ABC/versions"
        );
        assert_eq!(
            req(&["project", "roles", "ABC"]).path,
            "/rest/api/2/project/ABC/role"
        );
    }

    #[test]
    fn raw_path() {
        let r = req(&["raw", "/rest/api/2/configuration", "-q", "a=b"]);
        assert_eq!(r.path, "/rest/api/2/configuration");
        assert_eq!(r.query, kv(&[("a", "b")]));
    }
}
