//! Confluence Data Center REST API (`/rest/api`).

use anyhow::Result;
use clap::{Subcommand, ValueEnum};

use std::path::PathBuf;

use serde_json::{Value, json};

use super::RawArgs;
use super::jira::{parse_period, parse_search_text};
use crate::request::{ApiRequest, Guard, PageArgs, PageStyle, Prepare, read_file_arg, seg};
use crate::scope::{ContentQuery, cql_string};

const API: &str = "/rest/api";

#[derive(Debug, Clone, Subcommand)]
pub enum ConfluenceCommand {
    /// Spaces.
    #[command(subcommand)]
    Space(SpaceCmd),
    /// Pages, blog posts, comments and attachments.
    #[command(subcommand)]
    Content(ContentCmd),
    /// Find pages, blog posts, comments and attachments whose text matches.
    ///
    /// Searches titles, bodies and labels (or only titles with
    /// `--title-only`). Words are matched separately, with stemming; put a
    /// phrase in double quotes inside the argument (`'"exact phrase"'`), and
    /// use `*` or `?` as wildcards. Results are content objects with their
    /// `space`, as `content get` returns them.
    Search(SearchArgs),
    /// Users.
    #[command(subcommand)]
    User(UserCmd),
    /// Groups.
    #[command(subcommand)]
    Group(GroupCmd),
    /// Call any Confluence REST path (GET by default).
    Raw(RawArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ContentType {
    Page,
    Blogpost,
    Comment,
    Attachment,
}

impl ContentType {
    fn as_str(self) -> &'static str {
        match self {
            ContentType::Page => "page",
            ContentType::Blogpost => "blogpost",
            ContentType::Comment => "comment",
            ContentType::Attachment => "attachment",
        }
    }
}

/// `confluence search`: a text match with fixed filters. There is no
/// free-form CQL: the CLI builds the query itself, which keeps it inside the
/// allowed spaces.
#[derive(Debug, Clone, clap::Args)]
pub struct SearchArgs {
    /// Text to search for, e.g. `release checklist`.
    #[arg(value_parser = parse_search_text)]
    pub text: String,
    /// Match titles only, not page bodies and labels.
    #[arg(long)]
    pub title_only: bool,
    /// Only content in this space key, e.g. `DEV`. Repeat for several.
    #[arg(long = "space", value_name = "KEY")]
    pub spaces: Vec<String>,
    /// Only content of this type. Repeat for several.
    #[arg(long = "type", value_enum)]
    pub types: Vec<ContentType>,
    /// Only content changed within this period: a number and `m`, `h`, `d`
    /// or `w`, e.g. `7d`.
    #[arg(long, value_name = "PERIOD", value_parser = parse_period)]
    pub updated_since: Option<String>,
    /// Sort order: best match first (`relevance`), newest first (`updated`,
    /// `created`), or by `title`.
    #[arg(long, value_enum, default_value = "relevance")]
    pub order_by: SearchOrder,
    /// Comma-separated properties to expand, e.g. `body.storage,version`.
    /// `space` is always included.
    #[arg(long)]
    pub expand: Option<String>,
    #[command(flatten)]
    pub page: PageArgs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SearchOrder {
    Relevance,
    Updated,
    Created,
    Title,
}

impl SearchArgs {
    /// The query, minus the space clause, which the scope check adds.
    pub fn query(&self) -> ContentQuery {
        let field = if self.title_only { "title" } else { "text" };
        let mut clauses = vec![format!("{field} ~ {}", cql_string(&self.text))];
        if !self.types.is_empty() {
            let types: Vec<&str> = self.types.iter().map(|t| t.as_str()).collect();
            clauses.push(format!("type in ({})", types.join(", ")));
        }
        if let Some(period) = &self.updated_since {
            clauses.push(format!("lastmodified >= now(\"-{period}\")"));
        }
        let order_by = match self.order_by {
            SearchOrder::Relevance => "",
            SearchOrder::Updated => "lastmodified DESC",
            SearchOrder::Created => "created DESC",
            SearchOrder::Title => "title ASC",
        };
        ContentQuery {
            spaces: self.spaces.clone(),
            clauses,
            order_by: order_by.into(),
        }
    }

    /// `--expand` with `space` added, so results show (and can be checked
    /// against) their space.
    fn expand(&self) -> String {
        match &self.expand {
            Some(e) if e.split(',').any(|p| p.trim() == "space") => e.clone(),
            Some(e) if !e.trim().is_empty() => format!("{e},space"),
            _ => "space".into(),
        }
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum SpaceCmd {
    /// List spaces.
    List {
        /// `global` or `personal`.
        #[arg(long = "type")]
        space_type: Option<String>,
        /// Only these space keys. Repeat for several.
        #[arg(long = "key")]
        keys: Vec<String>,
        /// Comma-separated properties to expand, e.g. `description.plain,homepage`.
        #[arg(long)]
        expand: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Get a space by key.
    Get {
        /// Space key, e.g. `DEV` (or `~username` for a personal space).
        key: String,
        /// Comma-separated properties to expand, e.g. `description.plain,homepage`.
        #[arg(long)]
        expand: Option<String>,
    },
    /// Content in a space.
    Content {
        /// Space key, e.g. `DEV` (or `~username` for a personal space).
        key: String,
        /// Only content of this type.
        #[arg(long = "type", value_enum)]
        content_type: Option<ContentType>,
        /// `all` (default) or `root` for top-level pages only.
        #[arg(long)]
        depth: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum ContentCmd {
    /// List content, optionally filtered by space, type and title.
    List {
        /// Only content in this space key.
        #[arg(long)]
        space: Option<String>,
        /// Only content of this type.
        #[arg(long = "type", value_enum)]
        content_type: Option<ContentType>,
        /// Only content with exactly this title (combine with `--space`).
        #[arg(long)]
        title: Option<String>,
        /// `current` (default), `trashed`, `draft` or `any`.
        #[arg(long)]
        status: Option<String>,
        /// Comma-separated properties to expand, e.g. `body.storage,version`.
        #[arg(long)]
        expand: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Get content by id.
    Get {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// Comma-separated properties to expand, e.g. `body.storage,version`.
        #[arg(long)]
        expand: Option<String>,
        /// A historical version number.
        #[arg(long)]
        version: Option<u64>,
        /// Status to look for, e.g. `current` (default), `draft` or `trashed`.
        #[arg(long)]
        status: Option<String>,
    },
    /// Direct children of a piece of content.
    Children {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// Type of children to list.
        #[arg(long = "type", value_enum, default_value = "page")]
        content_type: ContentType,
        /// Comma-separated properties to expand, e.g. `body.storage,version`.
        #[arg(long)]
        expand: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// All descendants of a piece of content.
    Descendants {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// Type of descendants to list.
        #[arg(long = "type", value_enum, default_value = "page")]
        content_type: ContentType,
        /// Comma-separated properties to expand, e.g. `body.storage,version`.
        #[arg(long)]
        expand: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Attachments on a piece of content.
    Attachments {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// Only the attachment with this file name.
        #[arg(long)]
        filename: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Comments on a piece of content.
    Comments {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// `all` to include nested replies.
        #[arg(long)]
        depth: Option<String>,
        /// Comma-separated properties to expand, e.g. `body.storage,version`.
        #[arg(long)]
        expand: Option<String>,
        #[command(flatten)]
        page: PageArgs,
    },
    /// Labels on a piece of content.
    Labels {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        #[command(flatten)]
        page: PageArgs,
    },
    /// History (creator, versions, contributors).
    History {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// Comma-separated properties to expand, e.g.
        /// `contributors.publishers.users,previousVersion,nextVersion`.
        #[arg(long)]
        expand: Option<String>,
    },
    /// [write] Create a page or blog post. Prints the new content, with its id.
    Create {
        /// Space key, e.g. `DEV`.
        #[arg(long)]
        space: String,
        /// Title (unique within the space for pages).
        #[arg(long)]
        title: String,
        /// `page` or `blogpost`.
        #[arg(long = "type", value_enum, default_value = "page")]
        content_type: NewContentType,
        /// Parent page id, to create a child page.
        #[arg(long, value_name = "ID")]
        parent: Option<String>,
        #[command(flatten)]
        body: BodyArgs,
    },
    /// [write] Replace a page's body and/or title. The version number is
    /// looked up and incremented for you.
    Update {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// New title (default: unchanged).
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        body: BodyArgs,
        /// Version comment, shown in the page history.
        #[arg(long)]
        message: Option<String>,
        /// Mark as a minor edit (no notifications to watchers).
        #[arg(long)]
        minor_edit: bool,
    },
    /// [write] Move content to the space's trash.
    Delete {
        /// Content id (the `pageId` in a page's URL).
        id: String,
    },
    /// [write] Add a comment to a page or blog post.
    AddComment {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        #[command(flatten)]
        body: BodyArgs,
    },
    /// [write] Add labels.
    AddLabel {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// Label names, e.g. `release-notes`.
        #[arg(required = true)]
        labels: Vec<String>,
    },
    /// [write] Remove a label.
    RemoveLabel {
        /// Content id (the `pageId` in a page's URL).
        id: String,
        /// Label name.
        label: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum NewContentType {
    Page,
    Blogpost,
}

/// Markup of a body given on the command line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum Representation {
    /// Confluence storage format (XHTML), as `content get --expand
    /// body.storage` returns it.
    #[default]
    Storage,
    /// Confluence wiki markup, converted by the server.
    Wiki,
}

/// The body of new or updated content.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct BodyArgs {
    /// Body text.
    #[arg(long, value_name = "TEXT", conflicts_with = "body_file")]
    pub body: Option<String>,
    /// Read the body from this file, or `-` for stdin.
    #[arg(long, value_name = "PATH")]
    pub body_file: Option<PathBuf>,
    /// Markup of the body.
    #[arg(long, value_enum, default_value = "storage")]
    pub representation: Representation,
}

impl BodyArgs {
    /// The `body` object, if a body was given.
    fn json(&self) -> Result<Option<Value>> {
        let text = match (&self.body, &self.body_file) {
            (Some(t), _) => t.clone(),
            (None, Some(path)) => read_file_arg(path)?,
            (None, None) => return Ok(None),
        };
        let rep = match self.representation {
            Representation::Storage => "storage",
            Representation::Wiki => "wiki",
        };
        Ok(Some(
            json!({ rep: { "value": text, "representation": rep } }),
        ))
    }

    fn required(&self) -> Result<Value> {
        self.json()?
            .ok_or_else(|| anyhow::anyhow!("pass --body or --body-file"))
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum UserCmd {
    /// The user whose credentials are in use.
    Current,
    /// Get a user by username or user key.
    Get {
        /// Username (login name), e.g. `alice`.
        #[arg(long, required_unless_present = "key", conflicts_with = "key")]
        username: Option<String>,
        /// User key (the stable id Confluence assigns to a user).
        #[arg(long)]
        key: Option<String>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum GroupCmd {
    /// List groups.
    List {
        #[command(flatten)]
        page: PageArgs,
    },
    /// Members of a group.
    Members {
        /// Group name, e.g. `confluence-users`.
        name: String,
        #[command(flatten)]
        page: PageArgs,
    },
}

fn p(rest: &str) -> String {
    format!("{API}{rest}")
}

impl ConfluenceCommand {
    pub fn to_request(&self) -> Result<ApiRequest> {
        use PageStyle::Confluence as C;
        let req = match self {
            ConfluenceCommand::Space(cmd) => match cmd {
                SpaceCmd::List {
                    space_type,
                    keys,
                    expand,
                    page,
                } => {
                    let mut r = ApiRequest::get(p("/space")).opt("type", space_type.as_ref());
                    for k in keys {
                        r = r.param("spaceKey", k);
                    }
                    r.opt("expand", expand.as_ref()).paged(C, page)
                }
                SpaceCmd::Get { key, expand } => {
                    ApiRequest::get(p(&format!("/space/{}", seg(key))))
                        .opt("expand", expand.as_ref())
                }
                SpaceCmd::Content {
                    key,
                    content_type,
                    depth,
                    page,
                } => {
                    let path = match content_type {
                        Some(t) => format!("/space/{}/content/{}", seg(key), t.as_str()),
                        None => format!("/space/{}/content", seg(key)),
                    };
                    ApiRequest::get(p(&path))
                        .opt("depth", depth.as_ref())
                        .paged(C, page)
                }
            },
            ConfluenceCommand::Content(cmd) => cmd.to_request()?,
            ConfluenceCommand::Search(args) => ApiRequest::get(p("/content/search"))
                .param("expand", args.expand())
                .paged(C, &args.page),
            ConfluenceCommand::User(cmd) => match cmd {
                UserCmd::Current => ApiRequest::get(p("/user/current")),
                UserCmd::Get { username, key } => ApiRequest::get(p("/user"))
                    .opt("username", username.as_ref())
                    .opt("key", key.as_ref()),
            },
            ConfluenceCommand::Group(cmd) => match cmd {
                GroupCmd::List { page } => ApiRequest::get(p("/group")).paged(C, page),
                GroupCmd::Members { name, page } => {
                    ApiRequest::get(p(&format!("/group/{}/member", seg(name)))).paged(C, page)
                }
            },
            ConfluenceCommand::Raw(raw) => return raw.to_request(),
        };
        Ok(req.guard(self.guard()))
    }

    /// What the command touches, for the scope check.
    fn guard(&self) -> Guard {
        match self {
            ConfluenceCommand::Space(cmd) => match cmd {
                SpaceCmd::List { keys, .. } => Guard::ConfluenceSpaceList(keys.clone()),
                SpaceCmd::Get { key, .. } | SpaceCmd::Content { key, .. } => {
                    Guard::ConfluenceSpace(key.clone())
                }
            },
            ConfluenceCommand::Content(cmd) => match cmd {
                ContentCmd::List { space, .. } => Guard::ConfluenceContentList(space.clone()),
                ContentCmd::Get { id, .. }
                | ContentCmd::Children { id, .. }
                | ContentCmd::Descendants { id, .. }
                | ContentCmd::Attachments { id, .. }
                | ContentCmd::Comments { id, .. }
                | ContentCmd::Labels { id, .. }
                | ContentCmd::History { id, .. }
                | ContentCmd::Update { id, .. }
                | ContentCmd::Delete { id }
                | ContentCmd::AddComment { id, .. }
                | ContentCmd::AddLabel { id, .. }
                | ContentCmd::RemoveLabel { id, .. } => Guard::ConfluenceContent(id.clone()),
                ContentCmd::Create { space, parent, .. } => {
                    let mut guards = vec![Guard::ConfluenceSpace(space.clone())];
                    if let Some(parent) = parent {
                        guards.push(Guard::ConfluenceContent(parent.clone()));
                    }
                    Guard::All(guards)
                }
            },
            ConfluenceCommand::Search(args) => Guard::ConfluenceSearch(args.query()),
            ConfluenceCommand::User(UserCmd::Current) => Guard::Open,
            // Looking up other users and groups spans the whole instance.
            ConfluenceCommand::User(_) | ConfluenceCommand::Group(_) => Guard::Instance,
            ConfluenceCommand::Raw(_) => Guard::Raw,
        }
    }
}

impl ContentCmd {
    fn to_request(&self) -> Result<ApiRequest> {
        use PageStyle::Confluence as C;
        let content = |id: &str, rest: &str| p(&format!("/content/{}{rest}", seg(id)));
        Ok(match self {
            ContentCmd::List {
                space,
                content_type,
                title,
                status,
                expand,
                page,
            } => ApiRequest::get(p("/content"))
                .opt("spaceKey", space.as_ref())
                .opt("type", content_type.map(ContentType::as_str))
                .opt("title", title.as_ref())
                .opt("status", status.as_ref())
                .opt("expand", expand.as_ref())
                .paged(C, page),
            ContentCmd::Get {
                id,
                expand,
                version,
                status,
            } => ApiRequest::get(content(id, ""))
                .opt("expand", expand.as_ref())
                .opt("version", *version)
                .opt("status", status.as_ref()),
            ContentCmd::Children {
                id,
                content_type,
                expand,
                page,
            } => ApiRequest::get(content(id, &format!("/child/{}", content_type.as_str())))
                .opt("expand", expand.as_ref())
                .paged(C, page),
            ContentCmd::Descendants {
                id,
                content_type,
                expand,
                page,
            } => ApiRequest::get(content(
                id,
                &format!("/descendant/{}", content_type.as_str()),
            ))
            .opt("expand", expand.as_ref())
            .paged(C, page),
            ContentCmd::Attachments { id, filename, page } => {
                ApiRequest::get(content(id, "/child/attachment"))
                    .opt("filename", filename.as_ref())
                    .paged(C, page)
            }
            ContentCmd::Comments {
                id,
                depth,
                expand,
                page,
            } => ApiRequest::get(content(id, "/child/comment"))
                .opt("depth", depth.as_ref())
                .opt("expand", expand.as_ref())
                .paged(C, page),
            ContentCmd::Labels { id, page } => {
                ApiRequest::get(content(id, "/label")).paged(C, page)
            }
            ContentCmd::History { id, expand } => {
                ApiRequest::get(content(id, "/history")).opt("expand", expand.as_ref())
            }
            ContentCmd::Create {
                space,
                title,
                content_type,
                parent,
                body,
            } => {
                let kind = match content_type {
                    NewContentType::Page => "page",
                    NewContentType::Blogpost => "blogpost",
                };
                let mut req = json!({
                    "type": kind,
                    "title": title,
                    "space": { "key": space },
                    "body": body.json()?.unwrap_or_else(|| {
                        json!({ "storage": { "value": "", "representation": "storage" } })
                    }),
                });
                if let Some(parent) = parent {
                    req["ancestors"] = json!([{ "id": parent }]);
                }
                ApiRequest::post(p("/content")).json(req)
            }
            ContentCmd::Update {
                id,
                title,
                body,
                message,
                minor_edit,
            } => {
                let new_body = body.json()?;
                if title.is_none() && new_body.is_none() {
                    anyhow::bail!("nothing to change: pass --title, --body or --body-file");
                }
                let mut version = json!({ "minorEdit": minor_edit });
                if let Some(m) = message {
                    version["message"] = json!(m);
                }
                let mut req = json!({ "version": version });
                if let Some(t) = title {
                    req["title"] = json!(t);
                }
                match new_body {
                    Some(b) => req["body"] = b,
                    // A title-only change: Confluence still wants a body,
                    // so the prepare step keeps the current one.
                    None => req[crate::prepare::KEEP_BODY] = json!(true),
                }
                ApiRequest::put(content(id, ""))
                    .json(req)
                    .prepare(Prepare::ConfluenceUpdate { id: id.clone() })
            }
            ContentCmd::Delete { id } => ApiRequest::delete(content(id, "")),
            ContentCmd::AddComment { id, body } => ApiRequest::post(p("/content"))
                .json(json!({ "type": "comment", "body": body.required()? }))
                .prepare(Prepare::ConfluenceComment {
                    container: id.clone(),
                }),
            ContentCmd::AddLabel { id, labels } => {
                let list: Vec<Value> = labels
                    .iter()
                    .map(|l| json!({ "prefix": "global", "name": l }))
                    .collect();
                ApiRequest::post(content(id, "/label")).json(Value::Array(list))
            }
            ContentCmd::RemoveLabel { id, label } => {
                ApiRequest::delete(content(id, "/label")).param("name", label)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::cli::Cli;
    use crate::request::ApiRequest;
    use clap::Parser;

    fn req(args: &[&str]) -> ApiRequest {
        let mut argv = vec!["atlassian", "confluence"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).unwrap().to_request().unwrap()
    }

    #[test]
    fn space_list_with_keys() {
        let r = req(&[
            "space", "list", "--key", "DEV", "--key", "OPS", "--limit", "5",
        ]);
        assert_eq!(r.path, "/rest/api/space");
        assert_eq!(
            r.first_query(),
            vec![
                ("spaceKey".into(), "DEV".into()),
                ("spaceKey".into(), "OPS".into()),
                ("limit".into(), "5".into()),
            ]
        );
    }

    #[test]
    fn space_content_by_type() {
        assert_eq!(
            req(&["space", "content", "DEV"]).path,
            "/rest/api/space/DEV/content"
        );
        assert_eq!(
            req(&["space", "content", "DEV", "--type", "blogpost"]).path,
            "/rest/api/space/DEV/content/blogpost"
        );
    }

    #[test]
    fn content_paths() {
        assert_eq!(
            req(&["content", "get", "123"]).path,
            "/rest/api/content/123"
        );
        assert_eq!(
            req(&["content", "children", "123"]).path,
            "/rest/api/content/123/child/page"
        );
        assert_eq!(
            req(&["content", "children", "123", "--type", "comment"]).path,
            "/rest/api/content/123/child/comment"
        );
        assert_eq!(
            req(&["content", "descendants", "123"]).path,
            "/rest/api/content/123/descendant/page"
        );
        assert_eq!(
            req(&["content", "attachments", "123"]).path,
            "/rest/api/content/123/child/attachment"
        );
        assert_eq!(
            req(&["content", "labels", "123"]).path,
            "/rest/api/content/123/label"
        );
        assert_eq!(
            req(&["content", "history", "123"]).path,
            "/rest/api/content/123/history"
        );
        let r = req(&["content", "history", "123", "--expand", "previousVersion"]);
        assert_eq!(r.query, vec![("expand".into(), "previousVersion".into())]);
    }

    #[test]
    fn content_get_query() {
        let r = req(&[
            "content",
            "get",
            "1",
            "--expand",
            "body.storage",
            "--version",
            "3",
        ]);
        assert_eq!(
            r.query,
            vec![
                ("expand".into(), "body.storage".into()),
                ("version".into(), "3".into())
            ]
        );
    }

    #[test]
    fn cql_search_is_gone() {
        assert!(Cli::try_parse_from(["atlassian", "confluence", "search", "--cql", "x"]).is_err());
    }

    fn search_query(args: &[&str]) -> (ApiRequest, crate::scope::ContentQuery) {
        let mut argv = vec!["search"];
        argv.extend_from_slice(args);
        let r = req(&argv);
        let crate::request::Guard::ConfluenceSearch(query) = r.guard.clone() else {
            panic!("expected a search guard, got {:?}", r.guard);
        };
        (r, query)
    }

    #[test]
    fn search_builds_a_fixed_query() {
        let (r, query) = search_query(&[
            "release \"notes\" OR space = HR",
            "--space",
            "DEV",
            "--type",
            "page",
            "--type",
            "blogpost",
            "--updated-since",
            "2w",
            "--order-by",
            "updated",
            "--limit",
            "10",
        ]);
        assert_eq!(r.path, "/rest/api/content/search");
        // The CQL itself is added by the scope check, which knows the spaces.
        assert_eq!(
            r.first_query(),
            vec![
                ("expand".into(), "space".into()),
                ("limit".into(), "10".into())
            ]
        );
        assert_eq!(query.spaces, vec!["DEV".to_string()]);
        assert_eq!(
            query.cql(&query.spaces),
            r#"space in ("DEV") AND text ~ "release \"notes\" OR space = HR" AND type in (page, blogpost) AND lastmodified >= now("-2w") ORDER BY lastmodified DESC"#
        );
    }

    #[test]
    fn search_title_only_by_relevance() {
        let (_, query) = search_query(&["runbook", "--title-only"]);
        assert_eq!(query.cql(&[]), r#"title ~ "runbook""#);
    }

    #[test]
    fn search_always_expands_space() {
        let (r, _) = search_query(&["x", "--expand", "body.storage,version"]);
        assert_eq!(
            r.query,
            vec![("expand".into(), "body.storage,version,space".into())]
        );
        let (r, _) = search_query(&["x", "--expand", "space,version"]);
        assert_eq!(r.query, vec![("expand".into(), "space,version".into())]);
    }

    #[test]
    fn search_rejects_bad_values() {
        for args in [
            vec!["search"],
            vec!["search", " "],
            vec!["search", "x", "--updated-since", "7 days"],
            vec!["search", "x", "--type", "space"],
        ] {
            let mut argv = vec!["atlassian", "confluence"];
            argv.extend(args.iter().copied());
            assert!(Cli::try_parse_from(&argv).is_err(), "{argv:?}");
        }
    }

    #[test]
    fn guards() {
        use crate::request::Guard;
        assert_eq!(
            req(&["content", "get", "123"]).guard,
            Guard::ConfluenceContent("123".into())
        );
        assert_eq!(
            req(&["content", "list", "--space", "DEV"]).guard,
            Guard::ConfluenceContentList(Some("DEV".into()))
        );
        assert_eq!(
            req(&["space", "get", "DEV"]).guard,
            Guard::ConfluenceSpace("DEV".into())
        );
        assert_eq!(req(&["user", "current"]).guard, Guard::Open);
        assert_eq!(req(&["group", "list"]).guard, Guard::Instance);
    }

    #[test]
    fn user_get_requires_username_or_key() {
        assert!(Cli::try_parse_from(["atlassian", "confluence", "user", "get"]).is_err());
        let r = req(&["user", "get", "--key", "abc"]);
        assert_eq!(r.query, vec![("key".into(), "abc".into())]);
    }

    #[test]
    fn group_members_encodes_name() {
        assert_eq!(
            req(&["group", "members", "confluence users"]).path,
            "/rest/api/group/confluence%20users/member"
        );
    }
}
