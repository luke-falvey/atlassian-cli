//! A product-independent description of a single REST call.

use anyhow::{Context, Result, bail};
use clap::Args;
use serde_json::{Map, Value};

pub use crate::scope::Guard;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// Characters that are percent-encoded inside a single path segment.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'@');

/// Percent-encode one user-supplied path segment (issue key, repo slug, ...).
pub fn seg(s: &str) -> String {
    utf8_percent_encode(s, SEGMENT).to_string()
}

/// Percent-encode a `/`-separated file path, keeping the slashes.
pub fn path_segs(s: &str) -> String {
    s.split('/')
        .filter(|p| !p.is_empty())
        .map(seg)
        .collect::<Vec<_>>()
        .join("/")
}

/// How a product paginates its collection resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageStyle {
    /// Jira and Jira Software: `startAt` / `maxResults`, `total` / `isLast` in the body.
    Jira,
    /// Confluence: `start` / `limit`, `size` and `_links.next` in the body.
    Confluence,
    /// Bitbucket: `start` / `limit`, `isLastPage` / `nextPageStart` in the body.
    Bitbucket,
    /// Zephyr Scale: `startAt` / `maxResults`, and each page is a plain
    /// array; a short page is the last one.
    Zephyr,
}

/// Page size Zephyr Scale uses when `maxResults` isn't given.
pub const ZEPHYR_PAGE_SIZE: u64 = 200;

impl PageStyle {
    pub fn start_param(self) -> &'static str {
        match self {
            PageStyle::Jira | PageStyle::Zephyr => "startAt",
            PageStyle::Confluence | PageStyle::Bitbucket => "start",
        }
    }

    pub fn limit_param(self) -> &'static str {
        match self {
            PageStyle::Jira | PageStyle::Zephyr => "maxResults",
            PageStyle::Confluence | PageStyle::Bitbucket => "limit",
        }
    }
}

/// Paging flags shared by every list command.
#[derive(Debug, Clone, Default, Args, PartialEq, Eq)]
pub struct PageArgs {
    /// Index of the first result to return.
    #[arg(long)]
    pub start: Option<u64>,
    /// Maximum number of results per page.
    #[arg(long)]
    pub limit: Option<u64>,
    /// Follow pagination and print every result as one JSON array.
    #[arg(long, conflicts_with = "start")]
    pub all: bool,
}

/// Paging state attached to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paging {
    pub style: PageStyle,
    pub start: Option<u64>,
    pub limit: Option<u64>,
    pub all: bool,
}

/// The HTTP method of a request. Everything but `GET` changes data on the
/// server, and is refused in read-only mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
#[value(rename_all = "UPPER")]
pub enum Method {
    #[default]
    Get,
    Post,
    Put,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
        }
    }

    /// Whether the method changes data on the server.
    pub fn is_write(self) -> bool {
        self != Method::Get
    }
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A lookup to run just before a write is sent, to fill in what the server
/// insists on but the user shouldn't have to know (see `crate::prepare`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepare {
    /// Jira: turn a transition name into its id (`/transition/id` in the body).
    JiraTransition { issue: String, name: String },
    /// Confluence: set the next version number, and keep the current title
    /// and type unless the body sets them.
    ConfluenceUpdate { id: String },
    /// Confluence: set the comment's container type and space.
    ConfluenceComment { container: String },
    /// Bitbucket: add the pull request's current `version` as a query
    /// parameter (merge, decline, reopen). The path is the pull request's.
    BitbucketVersionQuery { pull_request: String },
    /// Bitbucket: fill the update body with the pull request's current
    /// version, title, description, reviewers and target branch.
    BitbucketPrUpdate { pull_request: String },
    /// Bitbucket: target the repository's default branch (`/toRef/id`).
    BitbucketDefaultBranch { repo: String },
}

/// A request relative to the product's base URL.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiRequest {
    pub method: Method,
    /// Absolute path below the base URL, e.g. `/rest/api/2/myself`.
    pub path: String,
    pub query: Vec<(String, String)>,
    pub paging: Option<Paging>,
    /// What the request touches, checked against the configured scope.
    pub guard: Guard,
    /// JSON request body.
    pub body: Option<Value>,
    /// Lookup to run before sending.
    pub prepare: Option<Prepare>,
}

impl ApiRequest {
    pub fn new(method: Method, path: impl Into<String>) -> Self {
        Self {
            method,
            path: path.into(),
            query: Vec::new(),
            paging: None,
            guard: Guard::Open,
            body: None,
            prepare: None,
        }
    }

    pub fn get(path: impl Into<String>) -> Self {
        Self::new(Method::Get, path)
    }

    pub fn post(path: impl Into<String>) -> Self {
        Self::new(Method::Post, path)
    }

    pub fn put(path: impl Into<String>) -> Self {
        Self::new(Method::Put, path)
    }

    pub fn delete(path: impl Into<String>) -> Self {
        Self::new(Method::Delete, path)
    }

    /// Set the JSON body.
    pub fn json(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    /// Run `prepare` before sending.
    pub fn prepare(mut self, prepare: Prepare) -> Self {
        self.prepare = Some(prepare);
        self
    }

    /// Say what the request touches, for the scope check.
    pub fn guard(mut self, guard: Guard) -> Self {
        self.guard = guard;
        self
    }

    /// Add a query parameter.
    pub fn param(mut self, key: &str, value: impl ToString) -> Self {
        self.query.push((key.to_string(), value.to_string()));
        self
    }

    /// Add a query parameter only when a value is present.
    pub fn opt<T: ToString>(self, key: &str, value: Option<T>) -> Self {
        match value {
            Some(v) => self.param(key, v),
            None => self,
        }
    }

    /// Add a boolean flag parameter (`key=true`) only when set.
    pub fn flag(self, key: &str, set: bool) -> Self {
        if set { self.param(key, true) } else { self }
    }

    /// Add `key=value` only when `set`.
    pub fn flag_value(self, key: &str, value: &str, set: bool) -> Self {
        if set { self.param(key, value) } else { self }
    }

    /// Mark the request as paginated in the given style.
    pub fn paged(mut self, style: PageStyle, page: &PageArgs) -> Self {
        self.paging = Some(Paging {
            style,
            start: page.start,
            limit: page.limit,
            all: page.all,
        });
        self
    }

    /// The query string for the first request, paging params included.
    pub fn first_query(&self) -> Vec<(String, String)> {
        let mut q = self.query.clone();
        if let Some(p) = &self.paging {
            if let Some(start) = p.start {
                q.push((p.style.start_param().to_string(), start.to_string()));
            }
            if let Some(limit) = p.limit {
                q.push((p.style.limit_param().to_string(), limit.to_string()));
            }
        }
        q
    }
}

/// A `--field` argument: `name=text` sets a string, `name:=json` sets any
/// JSON value (number, object, array, `null`, ...).
pub fn parse_field(s: &str) -> Result<(String, Value), String> {
    let eq = s
        .find('=')
        .ok_or_else(|| format!("expected name=text or name:=json, got `{s}`"))?;
    if eq > 0 && s.as_bytes()[eq - 1] == b':' {
        let name = &s[..eq - 1];
        let value = serde_json::from_str(&s[eq + 1..])
            .map_err(|e| format!("`{name}:=` needs a JSON value: {e}"))?;
        if name.is_empty() {
            return Err(format!("missing field name in `{s}`"));
        }
        return Ok((name.to_string(), value));
    }
    let name = &s[..eq];
    if name.is_empty() {
        return Err(format!("missing field name in `{s}`"));
    }
    Ok((name.to_string(), Value::String(s[eq + 1..].to_string())))
}

/// Read a `--data` argument: inline JSON, `@FILE`, or `-` for stdin.
pub fn read_json_arg(arg: &str) -> Result<Value> {
    let text = read_text_source(arg)?;
    serde_json::from_str(&text).with_context(|| format!("`{}` is not valid JSON", short(arg)))
}

/// Read a JSON object argument (see [`read_json_arg`]).
pub fn read_json_object(arg: &str) -> Result<Map<String, Value>> {
    match read_json_arg(arg)? {
        Value::Object(m) => Ok(m),
        other => bail!("expected a JSON object, got {}", kind(&other)),
    }
}

/// Inline text, `@FILE`, or `-` for stdin.
pub fn read_text_source(arg: &str) -> Result<String> {
    if arg == "-" {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
            .context("could not read stdin")?;
        Ok(text)
    } else if let Some(path) = arg.strip_prefix('@') {
        std::fs::read_to_string(path).with_context(|| format!("could not read {path}"))
    } else {
        Ok(arg.to_string())
    }
}

/// Read a file path argument, or stdin for `-`.
pub fn read_file_arg(path: &std::path::Path) -> Result<String> {
    if path.as_os_str() == "-" {
        read_text_source("-")
    } else {
        std::fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))
    }
}

fn short(s: &str) -> String {
    if s.chars().count() > 40 {
        format!("{}...", s.chars().take(40).collect::<String>())
    } else {
        s.to_string()
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// Parse a `key=value` command line argument.
pub fn parse_key_val(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .ok_or_else(|| format!("expected key=value, got `{s}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seg_encodes_reserved_characters() {
        assert_eq!(seg("ABC-123"), "ABC-123");
        assert_eq!(seg("my repo"), "my%20repo");
        assert_eq!(seg("a/b"), "a%2Fb");
        assert_eq!(seg("~user"), "~user");
    }

    #[test]
    fn path_segs_keeps_slashes() {
        assert_eq!(path_segs("src/main file.rs"), "src/main%20file.rs");
        assert_eq!(path_segs("/a//b/"), "a/b");
    }

    #[test]
    fn first_query_appends_paging_params() {
        let page = PageArgs {
            start: Some(5),
            limit: Some(10),
            all: false,
        };
        let r = ApiRequest::get("/x")
            .param("q", "1")
            .paged(PageStyle::Jira, &page);
        assert_eq!(
            r.first_query(),
            vec![
                ("q".into(), "1".into()),
                ("startAt".into(), "5".into()),
                ("maxResults".into(), "10".into()),
            ]
        );
    }

    #[test]
    fn page_param_names_per_style() {
        assert_eq!(PageStyle::Confluence.start_param(), "start");
        assert_eq!(PageStyle::Bitbucket.limit_param(), "limit");
    }

    #[test]
    fn opt_and_flag_skip_absent_values() {
        let r = ApiRequest::get("/x")
            .opt::<String>("a", None)
            .opt("b", Some("2"))
            .flag("c", false)
            .flag("d", true);
        assert_eq!(
            r.query,
            vec![("b".into(), "2".into()), ("d".into(), "true".into())]
        );
    }

    #[test]
    fn parse_field_text_and_json() {
        use serde_json::json;
        assert_eq!(
            parse_field("summary=a=b").unwrap(),
            ("summary".into(), json!("a=b"))
        );
        assert_eq!(
            parse_field("customfield_1:=3").unwrap(),
            ("customfield_1".into(), json!(3))
        );
        assert_eq!(
            parse_field("labels:=[\"x\"]").unwrap(),
            ("labels".into(), json!(["x"]))
        );
        assert!(parse_field("x:=not json").is_err());
        assert!(parse_field("=1").is_err());
        assert!(parse_field(":=1").is_err());
        assert!(parse_field("novalue").is_err());
    }

    #[test]
    fn json_args_inline_and_file() {
        assert_eq!(read_json_arg("{\"a\":1}").unwrap()["a"], 1);
        let dir = tempfile_dir();
        let path = dir.join("body.json");
        std::fs::write(&path, "[1]").unwrap();
        assert!(
            read_json_arg(&format!("@{}", path.display()))
                .unwrap()
                .is_array()
        );
        assert!(read_json_object(&format!("@{}", path.display())).is_err());
        assert!(read_json_arg("{nope").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("atl-request-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn methods() {
        assert!(!Method::Get.is_write());
        assert!(Method::Delete.is_write());
        assert_eq!(Method::Put.to_string(), "PUT");
        assert_eq!(ApiRequest::post("/x").method, Method::Post);
    }

    #[test]
    fn parse_key_val_splits_on_first_equals() {
        assert_eq!(
            parse_key_val("jql=a=b").unwrap(),
            ("jql".into(), "a=b".into())
        );
        assert!(parse_key_val("novalue").is_err());
    }
}
