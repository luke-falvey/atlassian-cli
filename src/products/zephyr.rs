//! Zephyr Scale (Server / Data Center) REST API (`/rest/atm/1.0`). The
//! app runs inside Jira, so it uses the Jira base URL and config section.
//!
//! Keys: test cases are `ABC-T12`, test runs (cycles) `ABC-R3` (`ABC-C3` on
//! older servers) and test plans `ABC-P1`. Searches are built from fixed
//! filters and always limited to one project.

use anyhow::{Result, bail};
use clap::{Subcommand, ValueEnum};
use serde_json::{Map, Value, json};

use crate::request::{ApiRequest, Guard, PageArgs, PageStyle, parse_field, read_json_object, seg};
use crate::scope::{ZephyrQuery, jql_string, zephyr_project};

const API: &str = "/rest/atm/1.0";

#[derive(Debug, Clone, Subcommand)]
pub enum ZephyrCommand {
    /// Test cases.
    #[command(subcommand)]
    TestCase(TestCaseCmd),
    /// Test runs (test cycles) and their results.
    #[command(subcommand)]
    TestRun(TestRunCmd),
    /// Test plans.
    #[command(subcommand)]
    TestPlan(TestPlanCmd),
    /// Folders for test cases, plans and runs.
    #[command(subcommand)]
    Folder(FolderCmd),
    /// Test environments of a project.
    #[command(subcommand)]
    Environment(EnvironmentCmd),
}

#[derive(Debug, Clone, Subcommand)]
pub enum TestCaseCmd {
    /// Get a test case by key.
    Get {
        /// Test case key, e.g. `ABC-T12`.
        key: String,
        /// Comma-separated fields to return, e.g. `key,name,status`.
        #[arg(long)]
        fields: Option<String>,
    },
    /// Search the test cases of a project.
    Search {
        /// Project key, e.g. `ABC`.
        #[arg(long)]
        project: String,
        #[command(flatten)]
        filter: TestCaseFilter,
        /// Comma-separated fields to return, e.g. `key,name,status`.
        #[arg(long)]
        fields: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Test cases linked to a Jira issue.
    ForIssue {
        /// Jira issue key, e.g. `ABC-123`.
        issue: String,
    },
    /// The latest result of a test case, across all test runs.
    LatestResult {
        /// Test case key, e.g. `ABC-T12`.
        key: String,
    },
    /// [write] Create a test case.
    Create {
        /// Project key, e.g. `ABC`.
        #[arg(long)]
        project: String,
        /// Test case name.
        #[arg(long)]
        name: String,
        #[command(flatten)]
        fields: TestCaseFields,
    },
    /// [write] Change a test case. Only the given options change; `--label`
    /// and `--issue` replace the whole list.
    Update {
        /// Test case key, e.g. `ABC-T12`.
        key: String,
        /// New name.
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        fields: TestCaseFields,
    },
    /// [write] Delete a test case.
    Delete {
        /// Test case key, e.g. `ABC-T12`.
        key: String,
    },
    /// [write] Record a result for a test case outside any test run.
    AddResult {
        /// Test case key, e.g. `ABC-T12`.
        key: String,
        #[command(flatten)]
        result: ResultFields,
    },
}

/// Fixed filters for `test-case search`, joined with AND.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct TestCaseFilter {
    /// Folder path, e.g. `/Regression/Payments`.
    #[arg(long)]
    pub folder: Option<String>,
    /// Status, e.g. `Draft`, `Approved` or `Deprecated`.
    #[arg(long)]
    pub status: Option<String>,
    /// Priority, e.g. `High`, `Normal` or `Low`.
    #[arg(long)]
    pub priority: Option<String>,
    /// Component name.
    #[arg(long)]
    pub component: Option<String>,
    /// Owner's Jira user key.
    #[arg(long)]
    pub owner: Option<String>,
    /// Label. Repeat for several: a test case matches if it has any of them.
    #[arg(long = "label", value_name = "LABEL")]
    pub labels: Vec<String>,
}

impl TestCaseFilter {
    fn clauses(&self) -> Vec<String> {
        let mut clauses = Vec::new();
        for (field, value) in [
            ("folder", &self.folder),
            ("status", &self.status),
            ("priority", &self.priority),
            ("component", &self.component),
            ("owner", &self.owner),
        ] {
            if let Some(v) = value {
                clauses.push(format!("{field} = {}", jql_string(v)));
            }
        }
        if !self.labels.is_empty() {
            let list: Vec<String> = self.labels.iter().map(|l| jql_string(l)).collect();
            clauses.push(format!("labels IN ({})", list.join(", ")));
        }
        clauses
    }
}

/// Fields of `test-case create` and `test-case update`.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct TestCaseFields {
    /// Objective (HTML allowed).
    #[arg(long)]
    pub objective: Option<String>,
    /// Precondition (HTML allowed).
    #[arg(long)]
    pub precondition: Option<String>,
    /// Folder path, e.g. `/Regression`. The folder must exist.
    #[arg(long)]
    pub folder: Option<String>,
    /// Status, e.g. `Draft` (case-sensitive).
    #[arg(long)]
    pub status: Option<String>,
    /// Priority, e.g. `Normal` (case-sensitive).
    #[arg(long)]
    pub priority: Option<String>,
    /// Component name.
    #[arg(long)]
    pub component: Option<String>,
    /// Owner's Jira user key.
    #[arg(long)]
    pub owner: Option<String>,
    /// Label. Repeat for several.
    #[arg(long = "label", value_name = "LABEL")]
    pub labels: Vec<String>,
    /// Jira issue key to link, e.g. `ABC-123`. Repeat for several.
    #[arg(long = "issue", value_name = "KEY")]
    pub issues: Vec<String>,
    /// Test step, as `description` or `description|expected result`.
    /// Repeat for several; they replace the whole script.
    #[arg(long = "step", value_name = "TEXT")]
    pub steps: Vec<String>,
    /// Any other field: `name=text`, or `name:=json` for other values, e.g.
    /// `customFields:='{"Team":"Web"}'`. Repeat for several.
    #[arg(long = "field", value_name = "NAME=VALUE", value_parser = parse_field)]
    pub fields: Vec<(String, Value)>,
    /// Starting request body: inline JSON, `@FILE`, or `-` for stdin. The
    /// other options are applied on top.
    #[arg(long, value_name = "JSON")]
    pub data: Option<String>,
}

impl TestCaseFields {
    fn body(&self) -> Result<Map<String, Value>> {
        let mut body = start_body(self.data.as_ref())?;
        set_opt(&mut body, "objective", &self.objective);
        set_opt(&mut body, "precondition", &self.precondition);
        set_opt(&mut body, "folder", &self.folder);
        set_opt(&mut body, "status", &self.status);
        set_opt(&mut body, "priority", &self.priority);
        set_opt(&mut body, "component", &self.component);
        set_opt(&mut body, "owner", &self.owner);
        if !self.labels.is_empty() {
            body.insert("labels".into(), json!(self.labels));
        }
        if !self.issues.is_empty() {
            body.insert("issueLinks".into(), json!(self.issues));
        }
        if !self.steps.is_empty() {
            let steps: Vec<Value> = self
                .steps
                .iter()
                .map(|s| match s.split_once('|') {
                    Some((d, e)) => json!({ "description": d.trim(), "expectedResult": e.trim() }),
                    None => json!({ "description": s }),
                })
                .collect();
            body.insert(
                "testScript".into(),
                json!({ "type": "STEP_BY_STEP", "steps": steps }),
            );
        }
        for (k, v) in &self.fields {
            body.insert(k.clone(), v.clone());
        }
        Ok(body)
    }

    /// Linked issues must be allowed too.
    fn guards(&self) -> Vec<Guard> {
        self.issues
            .iter()
            .map(|k| Guard::JiraIssue(k.clone()))
            .collect()
    }
}

/// Fields of a test result.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct ResultFields {
    /// Result status, e.g. `Pass`, `Fail`, `Blocked` or `Not Executed`.
    #[arg(long)]
    pub status: Option<String>,
    /// Environment name, as listed by `zephyr environment list`.
    #[arg(long)]
    pub environment: Option<String>,
    /// Comment (HTML allowed).
    #[arg(long)]
    pub comment: Option<String>,
    /// Jira user key of who ran the test.
    #[arg(long)]
    pub executed_by: Option<String>,
    /// Jira user key of who the test is assigned to.
    #[arg(long)]
    pub assigned_to: Option<String>,
    /// How long the test took, in milliseconds.
    #[arg(long, value_name = "MS")]
    pub execution_time: Option<u64>,
    /// Any other field: `name=text`, or `name:=json` for other values, e.g.
    /// `issueLinks:='["ABC-1"]'`. Repeat for several.
    #[arg(long = "field", value_name = "NAME=VALUE", value_parser = parse_field)]
    pub fields: Vec<(String, Value)>,
}

impl ResultFields {
    fn add_to(&self, body: &mut Map<String, Value>) {
        set_opt(body, "status", &self.status);
        set_opt(body, "environment", &self.environment);
        set_opt(body, "comment", &self.comment);
        set_opt(body, "executedBy", &self.executed_by);
        set_opt(body, "assignedTo", &self.assigned_to);
        if let Some(ms) = self.execution_time {
            body.insert("executionTime".into(), json!(ms));
        }
        for (k, v) in &self.fields {
            body.insert(k.clone(), v.clone());
        }
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum TestRunCmd {
    /// Get a test run by key, with its test cases.
    Get {
        /// Test run key, e.g. `ABC-R3` (or `ABC-C3`).
        key: String,
        /// Comma-separated fields to return, e.g. `key,name,status`.
        #[arg(long)]
        fields: Option<String>,
    },
    /// Search the test runs of a project.
    Search {
        /// Project key, e.g. `ABC`.
        #[arg(long)]
        project: String,
        /// Folder path, e.g. `/Release 2.0`.
        #[arg(long)]
        folder: Option<String>,
        /// Comma-separated fields to return, e.g. `key,name,status`.
        #[arg(long)]
        fields: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// All results recorded in a test run.
    Results {
        /// Test run key, e.g. `ABC-R3`.
        key: String,
    },
    /// [write] Create a test run. Its test cases are fixed when it is created.
    Create {
        /// Project key, e.g. `ABC`.
        #[arg(long)]
        project: String,
        /// Test run name.
        #[arg(long)]
        name: String,
        /// Test case key to include, e.g. `ABC-T12`. Repeat for several.
        #[arg(long = "test-case", value_name = "KEY")]
        test_cases: Vec<String>,
        /// Folder path of an existing test-run folder.
        #[arg(long)]
        folder: Option<String>,
        /// Test plan to add the run to, e.g. `ABC-P1`.
        #[arg(long, value_name = "KEY")]
        plan: Option<String>,
        /// Owner's Jira user key.
        #[arg(long)]
        owner: Option<String>,
        /// Planned start, e.g. `2026-01-05T09:00:00Z`.
        #[arg(long)]
        planned_start: Option<String>,
        /// Planned end, e.g. `2026-01-19T17:00:00Z`.
        #[arg(long)]
        planned_end: Option<String>,
        /// Any other field: `name=text`, or `name:=json` for other values.
        /// Repeat for several.
        #[arg(long = "field", value_name = "NAME=VALUE", value_parser = parse_field)]
        fields: Vec<(String, Value)>,
        /// Starting request body: inline JSON, `@FILE`, or `-` for stdin.
        /// The other options are applied on top.
        #[arg(long, value_name = "JSON")]
        data: Option<String>,
    },
    /// [write] Delete a test run and its results.
    Delete {
        /// Test run key, e.g. `ABC-R3`.
        key: String,
    },
    /// [write] Record a new result for a test case in a test run.
    AddResult {
        /// Test run key, e.g. `ABC-R3`.
        run: String,
        /// Test case key, e.g. `ABC-T12`.
        test_case: String,
        #[command(flatten)]
        result: ResultFields,
    },
    /// [write] Change the latest result of a test case in a test run. Only
    /// the given options change.
    UpdateResult {
        /// Test run key, e.g. `ABC-R3`.
        run: String,
        /// Test case key, e.g. `ABC-T12`.
        test_case: String,
        #[command(flatten)]
        result: ResultFields,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum TestPlanCmd {
    /// Get a test plan by key, with its test runs.
    Get {
        /// Test plan key, e.g. `ABC-P1`.
        key: String,
        /// Comma-separated fields to return, e.g. `key,name,status`.
        #[arg(long)]
        fields: Option<String>,
    },
    /// Search the test plans of a project.
    Search {
        /// Project key, e.g. `ABC`.
        #[arg(long)]
        project: String,
        /// Folder path, e.g. `/Release 2.0`.
        #[arg(long)]
        folder: Option<String>,
        /// Status, e.g. `Draft` or `Approved`.
        #[arg(long)]
        status: Option<String>,
        /// Comma-separated fields to return, e.g. `key,name,status`.
        #[arg(long)]
        fields: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// [write] Create a test plan.
    Create {
        /// Project key, e.g. `ABC`.
        #[arg(long)]
        project: String,
        /// Test plan name.
        #[arg(long)]
        name: String,
        #[command(flatten)]
        fields: TestPlanFields,
    },
    /// [write] Change a test plan. Only the given options change; `--label`
    /// and `--issue` replace the whole list.
    Update {
        /// Test plan key, e.g. `ABC-P1`.
        key: String,
        /// New name.
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        fields: TestPlanFields,
    },
    /// [write] Delete a test plan.
    Delete {
        /// Test plan key, e.g. `ABC-P1`.
        key: String,
    },
}

/// Fields of `test-plan create` and `test-plan update`.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct TestPlanFields {
    /// Objective (HTML allowed).
    #[arg(long)]
    pub objective: Option<String>,
    /// Folder path of an existing test-plan folder.
    #[arg(long)]
    pub folder: Option<String>,
    /// Status, e.g. `Draft` (case-sensitive).
    #[arg(long)]
    pub status: Option<String>,
    /// Owner's Jira user key.
    #[arg(long)]
    pub owner: Option<String>,
    /// Label. Repeat for several.
    #[arg(long = "label", value_name = "LABEL")]
    pub labels: Vec<String>,
    /// Jira issue key to link, e.g. `ABC-123`. Repeat for several.
    #[arg(long = "issue", value_name = "KEY")]
    pub issues: Vec<String>,
    /// Any other field: `name=text`, or `name:=json` for other values.
    /// Repeat for several.
    #[arg(long = "field", value_name = "NAME=VALUE", value_parser = parse_field)]
    pub fields: Vec<(String, Value)>,
    /// Starting request body: inline JSON, `@FILE`, or `-` for stdin. The
    /// other options are applied on top.
    #[arg(long, value_name = "JSON")]
    pub data: Option<String>,
}

impl TestPlanFields {
    fn body(&self) -> Result<Map<String, Value>> {
        let mut body = start_body(self.data.as_ref())?;
        set_opt(&mut body, "objective", &self.objective);
        set_opt(&mut body, "folder", &self.folder);
        set_opt(&mut body, "status", &self.status);
        set_opt(&mut body, "owner", &self.owner);
        if !self.labels.is_empty() {
            body.insert("labels".into(), json!(self.labels));
        }
        if !self.issues.is_empty() {
            body.insert("issueLinks".into(), json!(self.issues));
        }
        for (k, v) in &self.fields {
            body.insert(k.clone(), v.clone());
        }
        Ok(body)
    }

    fn guards(&self) -> Vec<Guard> {
        self.issues
            .iter()
            .map(|k| Guard::JiraIssue(k.clone()))
            .collect()
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum FolderCmd {
    /// [write] Create a folder. Parent folders must exist.
    Create {
        /// Project key, e.g. `ABC`.
        #[arg(long)]
        project: String,
        /// Full folder path, e.g. `/Regression/Payments`.
        #[arg(long)]
        name: String,
        /// What the folder holds.
        #[arg(long = "type", value_enum)]
        folder_type: FolderType,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FolderType {
    TestCase,
    TestPlan,
    TestRun,
}

impl FolderType {
    fn api_name(self) -> &'static str {
        match self {
            FolderType::TestCase => "TEST_CASE",
            FolderType::TestPlan => "TEST_PLAN",
            FolderType::TestRun => "TEST_RUN",
        }
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum EnvironmentCmd {
    /// List the test environments of a project.
    List {
        /// Project key, e.g. `ABC`.
        #[arg(long)]
        project: String,
    },
}

fn p(rest: &str) -> String {
    format!("{API}{rest}")
}

fn start_body(data: Option<&String>) -> Result<Map<String, Value>> {
    match data {
        Some(d) => read_json_object(d),
        None => Ok(Map::new()),
    }
}

fn set_opt(body: &mut Map<String, Value>, key: &str, value: &Option<String>) {
    if let Some(v) = value {
        body.insert(key.into(), json!(v));
    }
}

/// The project of a test case, run or plan key, for request bodies that
/// need it.
fn project_of(key: &str) -> Result<String> {
    match zephyr_project(key) {
        Some(p) => Ok(p.to_string()),
        None => bail!("`{key}` is not a Zephyr Scale key such as ABC-T12, ABC-R3 or ABC-P1"),
    }
}

fn search(path: &str, query: ZephyrQuery, fields: &Option<String>, page: &PageArgs) -> ApiRequest {
    ApiRequest::get(p(path))
        .opt("fields", fields.as_ref())
        .paged(PageStyle::Zephyr, page)
        .guard(Guard::ZephyrSearch(query))
}

fn all_of(first: Guard, rest: Vec<Guard>) -> Guard {
    if rest.is_empty() {
        return first;
    }
    let mut guards = vec![first];
    guards.extend(rest);
    Guard::All(guards)
}

impl ZephyrCommand {
    pub fn to_request(&self) -> Result<ApiRequest> {
        let key_guard = |k: &str| Guard::ZephyrKey(k.to_string());
        let project_guard = |k: &str| Guard::JiraProject(k.to_string());
        let case = |k: &str, rest: &str| p(&format!("/testcase/{}{rest}", seg(k)));
        let run = |k: &str, rest: &str| p(&format!("/testrun/{}{rest}", seg(k)));
        let plan = |k: &str| p(&format!("/testplan/{}", seg(k)));
        Ok(match self {
            ZephyrCommand::TestCase(cmd) => match cmd {
                TestCaseCmd::Get { key, fields } => ApiRequest::get(case(key, ""))
                    .opt("fields", fields.as_ref())
                    .guard(key_guard(key)),
                TestCaseCmd::Search {
                    project,
                    filter,
                    fields,
                    page,
                } => search(
                    "/testcase/search",
                    ZephyrQuery {
                        project: project.clone(),
                        clauses: filter.clauses(),
                    },
                    fields,
                    page,
                ),
                TestCaseCmd::ForIssue { issue } => {
                    ApiRequest::get(p(&format!("/issuelink/{}/testcases", seg(issue))))
                        .guard(Guard::JiraIssue(issue.clone()))
                }
                TestCaseCmd::LatestResult { key } => {
                    ApiRequest::get(case(key, "/testresult/latest")).guard(key_guard(key))
                }
                TestCaseCmd::Create {
                    project,
                    name,
                    fields,
                } => {
                    let mut body = fields.body()?;
                    body.insert("projectKey".into(), json!(project));
                    body.insert("name".into(), json!(name));
                    ApiRequest::post(p("/testcase"))
                        .json(Value::Object(body))
                        .guard(all_of(project_guard(project), fields.guards()))
                }
                TestCaseCmd::Update { key, name, fields } => {
                    let mut body = fields.body()?;
                    set_opt(&mut body, "name", name);
                    if body.is_empty() {
                        bail!("nothing to change: pass at least one option, e.g. --name");
                    }
                    ApiRequest::put(case(key, ""))
                        .json(Value::Object(body))
                        .guard(all_of(key_guard(key), fields.guards()))
                }
                TestCaseCmd::Delete { key } => {
                    ApiRequest::delete(case(key, "")).guard(key_guard(key))
                }
                TestCaseCmd::AddResult { key, result } => {
                    let mut body = Map::new();
                    body.insert("projectKey".into(), json!(project_of(key)?));
                    body.insert("testCaseKey".into(), json!(key));
                    result.add_to(&mut body);
                    ApiRequest::post(p("/testresult"))
                        .json(Value::Object(body))
                        .guard(key_guard(key))
                }
            },
            ZephyrCommand::TestRun(cmd) => match cmd {
                TestRunCmd::Get { key, fields } => ApiRequest::get(run(key, ""))
                    .opt("fields", fields.as_ref())
                    .guard(key_guard(key)),
                TestRunCmd::Search {
                    project,
                    folder,
                    fields,
                    page,
                } => search(
                    "/testrun/search",
                    ZephyrQuery {
                        project: project.clone(),
                        clauses: folder
                            .iter()
                            .map(|f| format!("folder = {}", jql_string(f)))
                            .collect(),
                    },
                    fields,
                    page,
                ),
                TestRunCmd::Results { key } => {
                    ApiRequest::get(run(key, "/testresults")).guard(key_guard(key))
                }
                TestRunCmd::Create {
                    project,
                    name,
                    test_cases,
                    folder,
                    plan: plan_key,
                    owner,
                    planned_start,
                    planned_end,
                    fields,
                    data,
                } => {
                    let mut body = start_body(data.as_ref())?;
                    body.insert("projectKey".into(), json!(project));
                    body.insert("name".into(), json!(name));
                    set_opt(&mut body, "folder", folder);
                    set_opt(&mut body, "testPlanKey", plan_key);
                    set_opt(&mut body, "owner", owner);
                    set_opt(&mut body, "plannedStartDate", planned_start);
                    set_opt(&mut body, "plannedEndDate", planned_end);
                    if !test_cases.is_empty() {
                        let items: Vec<Value> = test_cases
                            .iter()
                            .map(|k| json!({ "testCaseKey": k }))
                            .collect();
                        body.insert("items".into(), json!(items));
                    }
                    for (k, v) in fields {
                        body.insert(k.clone(), v.clone());
                    }
                    let mut others: Vec<Guard> = test_cases.iter().map(|k| key_guard(k)).collect();
                    others.extend(plan_key.iter().map(|k| key_guard(k)));
                    ApiRequest::post(p("/testrun"))
                        .json(Value::Object(body))
                        .guard(all_of(project_guard(project), others))
                }
                TestRunCmd::Delete { key } => {
                    ApiRequest::delete(run(key, "")).guard(key_guard(key))
                }
                TestRunCmd::AddResult {
                    run: run_key,
                    test_case,
                    result,
                }
                | TestRunCmd::UpdateResult {
                    run: run_key,
                    test_case,
                    result,
                } => {
                    let mut body = Map::new();
                    result.add_to(&mut body);
                    let path = run(run_key, &format!("/testcase/{}/testresult", seg(test_case)));
                    let req = if matches!(cmd, TestRunCmd::AddResult { .. }) {
                        ApiRequest::post(path)
                    } else {
                        if body.is_empty() {
                            bail!("nothing to change: pass at least one option, e.g. --status");
                        }
                        ApiRequest::put(path)
                    };
                    req.json(Value::Object(body))
                        .guard(Guard::All(vec![key_guard(run_key), key_guard(test_case)]))
                }
            },
            ZephyrCommand::TestPlan(cmd) => match cmd {
                TestPlanCmd::Get { key, fields } => ApiRequest::get(plan(key))
                    .opt("fields", fields.as_ref())
                    .guard(key_guard(key)),
                TestPlanCmd::Search {
                    project,
                    folder,
                    status,
                    fields,
                    page,
                } => {
                    let mut clauses = Vec::new();
                    if let Some(f) = folder {
                        clauses.push(format!("folder = {}", jql_string(f)));
                    }
                    if let Some(s) = status {
                        clauses.push(format!("status = {}", jql_string(s)));
                    }
                    search(
                        "/testplan/search",
                        ZephyrQuery {
                            project: project.clone(),
                            clauses,
                        },
                        fields,
                        page,
                    )
                }
                TestPlanCmd::Create {
                    project,
                    name,
                    fields,
                } => {
                    let mut body = fields.body()?;
                    body.insert("projectKey".into(), json!(project));
                    body.insert("name".into(), json!(name));
                    ApiRequest::post(p("/testplan"))
                        .json(Value::Object(body))
                        .guard(all_of(project_guard(project), fields.guards()))
                }
                TestPlanCmd::Update { key, name, fields } => {
                    let mut body = fields.body()?;
                    set_opt(&mut body, "name", name);
                    if body.is_empty() {
                        bail!("nothing to change: pass at least one option, e.g. --name");
                    }
                    ApiRequest::put(plan(key))
                        .json(Value::Object(body))
                        .guard(all_of(key_guard(key), fields.guards()))
                }
                TestPlanCmd::Delete { key } => ApiRequest::delete(plan(key)).guard(key_guard(key)),
            },
            ZephyrCommand::Folder(FolderCmd::Create {
                project,
                name,
                folder_type,
            }) => {
                if !name.starts_with('/') {
                    bail!("folder name must be a full path starting with `/`, e.g. /Regression");
                }
                ApiRequest::post(p("/folder"))
                    .json(json!({
                        "projectKey": project,
                        "name": name,
                        "type": folder_type.api_name(),
                    }))
                    .guard(project_guard(project))
            }
            ZephyrCommand::Environment(EnvironmentCmd::List { project }) => {
                ApiRequest::get(p("/environments"))
                    .param("projectKey", project)
                    .guard(project_guard(project))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::cli::Cli;
    use crate::request::{ApiRequest, Guard, Method, PageStyle};
    use clap::Parser;
    use serde_json::json;

    fn parse(args: &[&str]) -> anyhow::Result<ApiRequest> {
        let mut argv = vec!["atlassian", "zephyr"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).unwrap().to_request()
    }

    fn req(args: &[&str]) -> ApiRequest {
        parse(args).unwrap()
    }

    #[test]
    fn test_case_reads() {
        let r = req(&["test-case", "get", "ABC-T1", "--fields", "key,name"]);
        assert_eq!(r.path, "/rest/atm/1.0/testcase/ABC-T1");
        assert_eq!(r.query, vec![("fields".into(), "key,name".into())]);
        assert_eq!(r.guard, Guard::ZephyrKey("ABC-T1".into()));
        assert_eq!(
            req(&["test-case", "latest-result", "ABC-T1"]).path,
            "/rest/atm/1.0/testcase/ABC-T1/testresult/latest"
        );
        let r = req(&["test-case", "for-issue", "ABC-7"]);
        assert_eq!(r.path, "/rest/atm/1.0/issuelink/ABC-7/testcases");
        assert_eq!(r.guard, Guard::JiraIssue("ABC-7".into()));
    }

    #[test]
    fn test_case_search_builds_tql() {
        let r = req(&[
            "test-case",
            "search",
            "--project",
            "ABC",
            "--folder",
            "/Smoke",
            "--label",
            "ui",
            "--label",
            "api",
            "--limit",
            "5",
        ]);
        assert_eq!(r.path, "/rest/atm/1.0/testcase/search");
        assert_eq!(r.paging.as_ref().unwrap().style, PageStyle::Zephyr);
        assert_eq!(r.first_query(), vec![("maxResults".into(), "5".into())]);
        let Guard::ZephyrSearch(q) = &r.guard else {
            panic!("{:?}", r.guard)
        };
        assert_eq!(
            q.tql(),
            r#"projectKey = "ABC" AND folder = "/Smoke" AND labels IN ("ui", "api")"#
        );
        assert!(
            Cli::try_parse_from(["atlassian", "zephyr", "test-case", "search"]).is_err(),
            "--project is required"
        );
    }

    #[test]
    fn test_case_create_body() {
        let r = req(&[
            "test-case",
            "create",
            "--project",
            "ABC",
            "--name",
            "Login works",
            "--status",
            "Draft",
            "--issue",
            "ABC-9",
            "--step",
            "Open the page | The form shows",
            "--step",
            "Log in",
            "--field",
            "estimatedTime:=60000",
        ]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/rest/atm/1.0/testcase");
        assert_eq!(
            r.body,
            Some(json!({
                "projectKey": "ABC",
                "name": "Login works",
                "status": "Draft",
                "issueLinks": ["ABC-9"],
                "estimatedTime": 60000,
                "testScript": {"type": "STEP_BY_STEP", "steps": [
                    {"description": "Open the page", "expectedResult": "The form shows"},
                    {"description": "Log in"},
                ]},
            }))
        );
        assert_eq!(
            r.guard,
            Guard::All(vec![
                Guard::JiraProject("ABC".into()),
                Guard::JiraIssue("ABC-9".into())
            ])
        );
    }

    #[test]
    fn test_case_update_and_delete() {
        let r = req(&["test-case", "update", "ABC-T1", "--priority", "High"]);
        assert_eq!(r.method, Method::Put);
        assert_eq!(r.body, Some(json!({"priority": "High"})));
        assert!(parse(&["test-case", "update", "ABC-T1"]).is_err());
        let r = req(&["test-case", "delete", "ABC-T1"]);
        assert_eq!(r.method, Method::Delete);
        assert_eq!(r.path, "/rest/atm/1.0/testcase/ABC-T1");
    }

    #[test]
    fn results() {
        let r = req(&["test-case", "add-result", "ABC-T1", "--status", "Pass"]);
        assert_eq!(r.path, "/rest/atm/1.0/testresult");
        assert_eq!(
            r.body,
            Some(json!({"projectKey": "ABC", "testCaseKey": "ABC-T1", "status": "Pass"}))
        );
        assert!(parse(&["test-case", "add-result", "nope", "--status", "Pass"]).is_err());

        let r = req(&[
            "test-run",
            "add-result",
            "ABC-R2",
            "ABC-T1",
            "--status",
            "Fail",
            "--execution-time",
            "1500",
        ]);
        assert_eq!(r.method, Method::Post);
        assert_eq!(
            r.path,
            "/rest/atm/1.0/testrun/ABC-R2/testcase/ABC-T1/testresult"
        );
        assert_eq!(
            r.body,
            Some(json!({"status": "Fail", "executionTime": 1500}))
        );
        let r = req(&[
            "test-run",
            "update-result",
            "ABC-R2",
            "ABC-T1",
            "--comment",
            "ok",
        ]);
        assert_eq!(r.method, Method::Put);
        assert!(parse(&["test-run", "update-result", "ABC-R2", "ABC-T1"]).is_err());
    }

    #[test]
    fn test_run_create() {
        let r = req(&[
            "test-run",
            "create",
            "--project",
            "ABC",
            "--name",
            "Sprint 4",
            "--test-case",
            "ABC-T1",
            "--test-case",
            "ABC-T2",
            "--plan",
            "ABC-P1",
        ]);
        assert_eq!(r.path, "/rest/atm/1.0/testrun");
        assert_eq!(
            r.body,
            Some(json!({
                "projectKey": "ABC",
                "name": "Sprint 4",
                "testPlanKey": "ABC-P1",
                "items": [{"testCaseKey": "ABC-T1"}, {"testCaseKey": "ABC-T2"}],
            }))
        );
        let Guard::All(guards) = &r.guard else {
            panic!()
        };
        assert_eq!(guards.len(), 4);
    }

    #[test]
    fn test_run_and_plan_reads() {
        assert_eq!(
            req(&["test-run", "results", "ABC-R2"]).path,
            "/rest/atm/1.0/testrun/ABC-R2/testresults"
        );
        let r = req(&[
            "test-plan",
            "search",
            "--project",
            "ABC",
            "--status",
            "Draft",
        ]);
        let Guard::ZephyrSearch(q) = &r.guard else {
            panic!()
        };
        assert_eq!(q.tql(), r#"projectKey = "ABC" AND status = "Draft""#);
        let r = req(&["environment", "list", "--project", "ABC"]);
        assert_eq!(r.path, "/rest/atm/1.0/environments");
        assert_eq!(r.query, vec![("projectKey".into(), "ABC".into())]);
    }

    #[test]
    fn folder_create() {
        let r = req(&[
            "folder",
            "create",
            "--project",
            "ABC",
            "--name",
            "/Smoke",
            "--type",
            "test-run",
        ]);
        assert_eq!(
            r.body,
            Some(json!({"projectKey": "ABC", "name": "/Smoke", "type": "TEST_RUN"}))
        );
        assert!(
            parse(&[
                "folder",
                "create",
                "--project",
                "ABC",
                "--name",
                "Smoke",
                "--type",
                "test-case"
            ])
            .is_err()
        );
    }

    #[test]
    fn zephyr_scale_alias() {
        let r = Cli::try_parse_from(["atlassian", "zephyr-scale", "test-plan", "get", "ABC-P1"])
            .unwrap()
            .to_request()
            .unwrap();
        assert_eq!(r.path, "/rest/atm/1.0/testplan/ABC-P1");
    }
}
