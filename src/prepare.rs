//! Lookups run just before a write is sent, to fill in what the server
//! insists on but the user shouldn't have to know: the next Confluence page
//! version, a Bitbucket pull request's version, a Jira transition's id.
//!
//! They run after the read-only and scope checks, and only send `GET`s.

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::client::{Client, Output};
use crate::request::{ApiRequest, Prepare, seg};

/// Run the request's [`Prepare`] step, if it has one, updating its body or
/// query.
pub async fn run(req: &mut ApiRequest, client: &Client) -> Result<()> {
    let Some(prepare) = req.prepare.clone() else {
        return Ok(());
    };
    match prepare {
        Prepare::JiraTransition { issue, name } => {
            let path = format!("/rest/api/2/issue/{}/transitions", seg(&issue));
            let available = fetch(client, &path, &[]).await?;
            let id = transition_id(&available, &name)
                .with_context(|| format!("can't transition {issue}"))?;
            body(req).insert("transition".into(), json!({ "id": id }));
        }
        Prepare::ConfluenceUpdate { id } => {
            let path = format!("/rest/api/content/{}", seg(&id));
            let keep_body = req
                .body
                .as_ref()
                .is_some_and(|b| b.get(KEEP_BODY).is_some());
            let expand = if keep_body {
                "version,body.storage"
            } else {
                "version"
            };
            let current = fetch(client, &path, &[("expand", expand)]).await?;
            fill_confluence_update(body(req), &current)
                .with_context(|| format!("can't update content {id}"))?;
        }
        Prepare::ConfluenceComment { container } => {
            let path = format!("/rest/api/content/{}", seg(&container));
            let current = fetch(client, &path, &[("expand", "space")]).await?;
            let kind = current
                .get("type")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("can't tell what type content {container} is"))?;
            let body = body(req);
            body.insert("container".into(), json!({ "id": container, "type": kind }));
            if let Some(space) = current.pointer("/space/key").and_then(Value::as_str) {
                body.insert("space".into(), json!({ "key": space }));
            }
        }
        Prepare::BitbucketVersionQuery { pull_request } => {
            let current = fetch(client, &pull_request, &[]).await?;
            let version = pr_version(&current)?;
            req.query.push(("version".into(), version.to_string()));
        }
        Prepare::BitbucketPrUpdate { pull_request } => {
            let current = fetch(client, &pull_request, &[]).await?;
            fill_pr_update(body(req), &current)?;
        }
        Prepare::BitbucketDefaultBranch { repo } => {
            let path = format!("{repo}/branches/default");
            let branch = fetch(client, &path, &[]).await?;
            let id = branch
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("the repository has no default branch; pass --to"))?;
            let body = body(req);
            let repository = body
                .get("fromRef")
                .and_then(|r| r.get("repository"))
                .cloned()
                .unwrap_or(Value::Null);
            body.insert(
                "toRef".into(),
                json!({ "id": id, "repository": repository }),
            );
        }
    }
    Ok(())
}

async fn fetch(client: &Client, path: &str, query: &[(&str, &str)]) -> Result<Value> {
    let query: Vec<(String, String)> = query
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    match client.get(path, &query).await? {
        Output::Json(v) => Ok(v),
        Output::Text(_) => bail!("GET {path} did not return JSON"),
    }
}

/// The request body as an object, created if missing.
fn body(req: &mut ApiRequest) -> &mut Map<String, Value> {
    let body = req.body.get_or_insert_with(|| json!({}));
    if !body.is_object() {
        *body = json!({});
    }
    body.as_object_mut().expect("just made an object")
}

/// The id of the transition called `name` (or with id `name`), matching the
/// transition's own name or the status it leads to, ignoring case.
pub fn transition_id(available: &Value, name: &str) -> Result<String> {
    let transitions = available
        .get("transitions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let str_at = |t: &Value, ptr: &str| t.pointer(ptr).and_then(Value::as_str).map(String::from);
    let id_of = |t: &Value| {
        str_at(t, "/id").or_else(|| t.get("id").and_then(Value::as_u64).map(|n| n.to_string()))
    };
    let wanted = name.trim();
    for field in ["/id", "/name", "/to/name"] {
        if let Some(t) = transitions.iter().find(|t| {
            let value = if field == "/id" {
                id_of(t)
            } else {
                str_at(t, field)
            };
            value.is_some_and(|v| v.eq_ignore_ascii_case(wanted))
        }) && let Some(id) = id_of(t)
        {
            return Ok(id);
        }
    }
    let names: Vec<String> = transitions
        .iter()
        .filter_map(|t| {
            let id = id_of(t)?;
            let name = str_at(t, "/name").unwrap_or_default();
            Some(match str_at(t, "/to/name") {
                Some(to) if !to.eq_ignore_ascii_case(&name) => format!("{name} ({id}, to {to})"),
                _ => format!("{name} ({id})"),
            })
        })
        .collect();
    if names.is_empty() {
        bail!("no transitions are available to you");
    }
    bail!(
        "no transition called `{name}`; available: {}",
        names.join(", ")
    )
}

/// Marker in a Confluence update body: keep the current page body.
pub const KEEP_BODY: &str = "keepBody";

/// Set the next version number, and keep the current title and type (and
/// body, when the update only changes the title).
pub fn fill_confluence_update(body: &mut Map<String, Value>, current: &Value) -> Result<()> {
    if body.remove(KEEP_BODY).is_some() {
        let storage = current
            .pointer("/body/storage")
            .ok_or_else(|| anyhow!("the server didn't return the current body"))?;
        body.insert(
            "body".into(),
            json!({ "storage": {
                "value": storage.get("value").cloned().unwrap_or(json!("")),
                "representation": "storage",
            }}),
        );
    }
    let number = current
        .pointer("/version/number")
        .and_then(Value::as_u64)
        .ok_or_else(|| anyhow!("the server didn't say which version is current"))?;
    let version = body.entry("version").or_insert_with(|| json!({}));
    if !version.is_object() {
        *version = json!({});
    }
    version["number"] = json!(number + 1);
    for key in ["title", "type"] {
        if !body.contains_key(key)
            && let Some(v) = current.get(key)
        {
            body.insert(key.into(), v.clone());
        }
    }
    Ok(())
}

fn pr_version(current: &Value) -> Result<u64> {
    current
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| anyhow!("the server didn't say which version the pull request is at"))
}

/// Bitbucket replaces the whole pull request on update: send the current
/// version, and keep whatever the user didn't change.
pub fn fill_pr_update(body: &mut Map<String, Value>, current: &Value) -> Result<()> {
    body.insert("version".into(), json!(pr_version(current)?));
    for key in ["title", "description"] {
        if !body.contains_key(key)
            && let Some(v) = current.get(key)
        {
            body.insert(key.into(), v.clone());
        }
    }
    if !body.contains_key("reviewers") {
        let reviewers: Vec<Value> = current
            .get("reviewers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| r.pointer("/user/name"))
            .map(|name| json!({ "user": { "name": name } }))
            .collect();
        body.insert("reviewers".into(), Value::Array(reviewers));
    }
    if !body.contains_key("toRef")
        && let Some(id) = current.pointer("/toRef/id")
    {
        body.insert("toRef".into(), json!({ "id": id }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transitions() -> Value {
        json!({"transitions": [
            {"id": "11", "name": "Start Progress", "to": {"name": "In Progress"}},
            {"id": "31", "name": "Done", "to": {"name": "Done"}},
        ]})
    }

    #[test]
    fn transition_by_name_status_or_id() {
        assert_eq!(
            transition_id(&transitions(), "start progress").unwrap(),
            "11"
        );
        assert_eq!(transition_id(&transitions(), "In Progress").unwrap(), "11");
        assert_eq!(transition_id(&transitions(), "31").unwrap(), "31");
        let err = transition_id(&transitions(), "Close")
            .unwrap_err()
            .to_string();
        assert!(err.contains("Start Progress (11, to In Progress)"), "{err}");
        assert!(err.contains("Done (31)"), "{err}");
        assert!(transition_id(&json!({}), "x").is_err());
    }

    #[test]
    fn confluence_update_bumps_version_and_keeps_title() {
        let current = json!({"type": "page", "title": "Old", "version": {"number": 7}});
        let mut body = json!({"version": {"message": "m"}, "body": {}})
            .as_object()
            .unwrap()
            .clone();
        fill_confluence_update(&mut body, &current).unwrap();
        assert_eq!(body["version"], json!({"message": "m", "number": 8}));
        assert_eq!(body["title"], "Old");
        assert_eq!(body["type"], "page");

        let mut body = json!({"title": "New"}).as_object().unwrap().clone();
        fill_confluence_update(&mut body, &current).unwrap();
        assert_eq!(body["title"], "New");

        let current = json!({"type": "page", "title": "Old", "version": {"number": 1},
            "body": {"storage": {"value": "<p>x</p>", "representation": "storage"}}});
        let mut body = json!({"title": "New", "keepBody": true})
            .as_object()
            .unwrap()
            .clone();
        fill_confluence_update(&mut body, &current).unwrap();
        assert!(!body.contains_key("keepBody"));
        assert_eq!(body["body"]["storage"]["value"], "<p>x</p>");
        assert!(fill_confluence_update(&mut Map::new(), &json!({})).is_err());
    }

    #[test]
    fn pr_update_keeps_unchanged_fields() {
        let current = json!({
            "version": 3, "title": "T", "description": "D",
            "reviewers": [{"user": {"name": "bob", "id": 1}, "approved": false}],
            "toRef": {"id": "refs/heads/main", "displayId": "main"}
        });
        let mut body = json!({"title": "New"}).as_object().unwrap().clone();
        fill_pr_update(&mut body, &current).unwrap();
        assert_eq!(
            Value::Object(body),
            json!({
                "version": 3, "title": "New", "description": "D",
                "reviewers": [{"user": {"name": "bob"}}],
                "toRef": {"id": "refs/heads/main"}
            })
        );
    }
}
