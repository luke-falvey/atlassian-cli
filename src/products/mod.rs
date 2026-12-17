//! One module per Atlassian product. Each defines a clap `Subcommand` tree
//! (resource → action) whose leaves turn into an [`ApiRequest`].

pub mod agile;
pub mod bitbucket;
pub mod confluence;
pub mod jira;
pub mod zephyr;

use anyhow::{Result, bail};
use clap::{Args, Subcommand};

use crate::request::{ApiRequest, Method, parse_key_val, read_json_arg};

/// `raw`: call any path below the base URL. A fallback for endpoints that
/// don't have their own command yet.
#[derive(Debug, Clone, Args)]
pub struct RawArgs {
    /// Path below the base URL, starting with `/`: e.g. `/rest/api/2/serverInfo` (Jira),
    /// `/rest/api/space` (Confluence) or `/rest/api/latest/projects` (Bitbucket).
    pub path: String,
    /// Query parameter as key=value. Repeat for several parameters.
    #[arg(short, long = "query", value_name = "KEY=VALUE", value_parser = parse_key_val)]
    pub query: Vec<(String, String)>,
    /// HTTP method. Anything but GET is a write, refused in read-only mode.
    #[arg(short = 'X', long, value_enum, default_value = "GET")]
    pub method: Method,
    /// JSON request body: inline, `@FILE`, or `-` for stdin. Needs a
    /// `--method` other than GET.
    #[arg(short, long, value_name = "JSON")]
    pub data: Option<String>,
}

impl RawArgs {
    pub fn to_request(&self) -> Result<ApiRequest> {
        if !self.path.starts_with('/') {
            bail!("raw path must start with `/`, got `{}`", self.path);
        }
        let mut req =
            ApiRequest::new(self.method, self.path.clone()).guard(crate::request::Guard::Raw);
        req.query = self.query.clone();
        if let Some(data) = &self.data {
            if self.method == Method::Get {
                bail!("--data needs --method POST, PUT or DELETE");
            }
            req.body = Some(read_json_arg(data)?);
        }
        Ok(req)
    }
}

/// Actions for small lookup resources that can only be listed or fetched by id.
#[derive(Debug, Clone, Subcommand)]
pub enum ListGet {
    /// List all.
    List,
    /// Get one by id.
    Get {
        /// Id of the item, as shown by `list`.
        id: String,
    },
}

impl ListGet {
    /// `/base` for `list`, `/base/{id}` for `get`.
    pub fn to_request(&self, base: &str) -> ApiRequest {
        match self {
            ListGet::List => ApiRequest::get(base),
            ListGet::Get { id } => ApiRequest::get(format!("{base}/{}", crate::request::seg(id))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(path: &str) -> RawArgs {
        RawArgs {
            path: path.into(),
            query: vec![],
            method: Method::Get,
            data: None,
        }
    }

    #[test]
    fn raw_requires_leading_slash() {
        assert!(raw("rest/api/2/myself").to_request().is_err());
    }

    #[test]
    fn raw_passes_query_through() {
        let mut args = raw("/rest/x");
        args.query = vec![("a".into(), "1".into())];
        let r = args.to_request().unwrap();
        assert_eq!(r.path, "/rest/x");
        assert_eq!(r.method, Method::Get);
        assert_eq!(r.query, vec![("a".into(), "1".into())]);
    }

    #[test]
    fn raw_write_with_body() {
        let mut args = raw("/rest/x");
        args.data = Some(r#"{"a": 1}"#.into());
        assert!(args.to_request().is_err(), "GET with a body");
        args.method = Method::Post;
        let r = args.to_request().unwrap();
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.body, Some(serde_json::json!({"a": 1})));
    }

    #[test]
    fn list_get_paths() {
        assert_eq!(ListGet::List.to_request("/p").path, "/p");
        assert_eq!(
            ListGet::Get { id: "1 2".into() }.to_request("/p").path,
            "/p/1%202"
        );
    }
}
