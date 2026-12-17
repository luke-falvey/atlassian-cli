//! Write commands end to end: the read-only gate, the scope check on
//! writes, request bodies, and the lookups some writes make first.

mod support;

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::{Value, json};
use support::{TestConfig, credentials_toml, expected_auth};
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn atlassian() -> Command {
    let mut cmd = Command::cargo_bin("atlassian").unwrap();
    cmd.env_remove("ATLASSIAN_READ_ONLY");
    cmd
}

fn args(server: &MockServer, config: &TestConfig, rest: &[&str]) -> Vec<String> {
    let mut v = vec![
        "--base-url".to_string(),
        server.uri(),
        "--config".to_string(),
        config.path.display().to_string(),
    ];
    v.extend(rest.iter().map(|s| s.to_string()));
    v
}

/// A config that allows writes, plus `extra`.
fn writable(extra: &str) -> TestConfig {
    TestConfig::with(&format!("read_only = false\n{}{extra}", credentials_toml()))
}

/// Run the binary and return stdout as JSON; it must succeed.
async fn run_ok(args: Vec<String>) -> Value {
    let out = tokio::task::spawn_blocking(move || atlassian().args(&args).assert().success())
        .await
        .unwrap();
    serde_json::from_slice(&out.get_output().stdout).unwrap()
}

/// Run the binary with `env` set; it must fail. Returns stderr.
async fn run_err(args: Vec<String>, env: &[(&str, &str)]) -> String {
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let out = tokio::task::spawn_blocking(move || {
        let mut cmd = atlassian();
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.args(&args).assert().failure()
    })
    .await
    .unwrap();
    String::from_utf8_lossy(&out.get_output().stderr).into_owned()
}

/// Fails the test (on drop) if any request at all reaches the server.
async fn forbid_requests(server: &MockServer) {
    Mock::given(|_: &Request| true)
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .named("any request")
        .mount(server)
        .await;
}

const COMMENT: &[&str] = &["jira", "issue", "add-comment", "ABC-1", "hello"];

#[tokio::test(flavor = "multi_thread")]
async fn writes_are_refused_by_default_and_nothing_is_sent() {
    let server = MockServer::start().await;
    forbid_requests(&server).await;
    let config = TestConfig::new();
    let err = run_err(args(&server, &config, COMMENT), &[]).await;
    assert!(err.contains("read-only"), "{err}");
    assert!(
        err.contains("POST /rest/api/2/issue/ABC-1/comment"),
        "{err}"
    );
    assert!(err.contains("off by default"), "{err}");
    assert!(err.contains("read_only = false"), "{err}");

    let log = config.log_entries();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0]["outcome"], "denied");
    assert!(
        log[0]["reason"].as_str().unwrap().contains("read-only"),
        "{log:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_still_work_in_read_only_mode() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rest/api/2/myself"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"name": "me"})))
        .expect(1)
        .mount(&server)
        .await;
    let config = TestConfig::with(&format!("read_only = true\n{}", credentials_toml()));
    let out = run_ok(args(&server, &config, &["jira", "myself", "--read-only"])).await;
    assert_eq!(out, json!({"name": "me"}));
}

#[tokio::test(flavor = "multi_thread")]
async fn read_only_flag_env_and_section_override_the_file() {
    let server = MockServer::start().await;
    forbid_requests(&server).await;

    let config = writable("");
    let mut flag = args(&server, &config, COMMENT);
    flag.push("--read-only".into());
    let err = run_err(flag, &[]).await;
    assert!(err.contains("--read-only"), "{err}");

    let err = run_err(
        args(&server, &config, COMMENT),
        &[("ATLASSIAN_READ_ONLY", "true")],
    )
    .await;
    assert!(err.contains("read-only"), "{err}");

    let config = writable("\n[jira]\nread_only = true\n");
    let err = run_err(args(&server, &config, COMMENT), &[]).await;
    assert!(err.contains("[jira] section"), "{err}");

    let config = writable("");
    let raw = args(
        &server,
        &config,
        &["jira", "raw", "-X", "DELETE", "/rest/api/2/issue/ABC-1"],
    );
    let mut raw_flag = raw.clone();
    raw_flag.push("--read-only".into());
    let err = run_err(raw_flag, &[]).await;
    assert!(err.contains("DELETE /rest/api/2/issue/ABC-1"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_send_method_and_json_body_when_allowed() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/rest/api/2/issue/ABC-1/comment"))
        .and(header("authorization", expected_auth().as_str()))
        .and(header("content-type", "application/json"))
        .and(header("x-atlassian-token", "no-check"))
        .and(body_json(json!({"body": "hello"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": "10001"})))
        .expect(1)
        .mount(&server)
        .await;
    let config = writable("");
    let out = run_ok(args(&server, &config, COMMENT)).await;
    assert_eq!(out, json!({"id": "10001"}));
    let log = config.log_entries();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0]["method"], "POST");
    assert_eq!(log[0]["status"], 201);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_content_responses_print_the_status() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/rest/api/2/issue/ABC-1"))
        .and(query_param("deleteSubtasks", "true"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let config = writable("");
    let out = run_ok(args(
        &server,
        &config,
        &["jira", "issue", "delete", "ABC-1", "--delete-subtasks"],
    ))
    .await;
    assert_eq!(out, json!({"status": 204}));
}

#[tokio::test(flavor = "multi_thread")]
async fn scope_applies_to_writes() {
    let server = MockServer::start().await;
    forbid_requests(&server).await;
    let config = writable("\n[jira.scope]\nprojects = [\"ABC\"]\n");
    let err = run_err(
        args(
            &server,
            &config,
            &["jira", "issue", "add-comment", "XYZ-1", "hi"],
        ),
        &[],
    )
    .await;
    assert!(err.contains("blocked by scope"), "{err}");

    // Both issues of a link must be allowed.
    let err = run_err(
        args(
            &server,
            &config,
            &[
                "jira",
                "issue",
                "link",
                "--type",
                "Blocks",
                "--inward",
                "ABC-1",
                "--outward",
                "XYZ-2",
            ],
        ),
        &[],
    )
    .await;
    assert!(err.contains("`XYZ`"), "{err}");

    let err = run_err(
        args(
            &server,
            &config,
            &[
                "jira",
                "issue",
                "create",
                "--project",
                "XYZ",
                "--type",
                "Bug",
                "--summary",
                "s",
            ],
        ),
        &[],
    )
    .await;
    assert!(err.contains("blocked by scope"), "{err}");

    // raw writes are blocked with the scope, like raw reads.
    let err = run_err(
        args(
            &server,
            &config,
            &["jira", "raw", "-X", "POST", "/rest/api/2/issue"],
        ),
        &[],
    )
    .await;
    assert!(err.contains("`raw`"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn issue_create_builds_fields() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/rest/api/2/issue"))
        .and(body_json(json!({"fields": {
            "project": {"key": "ABC"},
            "issuetype": {"name": "Task"},
            "summary": "Do it",
            "labels": ["a", "b"],
            "priority": {"name": "High"},
            "customfield_1": {"value": "x"},
            "environment": "prod",
        }})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"key": "ABC-9"})))
        .expect(1)
        .mount(&server)
        .await;
    let config = writable("");
    let out = run_ok(args(
        &server,
        &config,
        &[
            "jira",
            "issue",
            "create",
            "--project",
            "ABC",
            "--type",
            "Task",
            "--summary",
            "Do it",
            "--label",
            "a",
            "--label",
            "b",
            "--priority",
            "High",
            "--field",
            r#"customfield_1:={"value":"x"}"#,
            "--data",
            r#"{"fields": {"environment": "prod"}}"#,
        ],
    ))
    .await;
    assert_eq!(out["key"], "ABC-9");
}

#[tokio::test(flavor = "multi_thread")]
async fn transition_by_name_looks_up_its_id() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rest/api/2/issue/ABC-1/transitions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"transitions": [
                {"id": "11", "name": "Start Progress", "to": {"name": "In Progress"}},
                {"id": "31", "name": "Done", "to": {"name": "Done"}},
            ]})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rest/api/2/issue/ABC-1/transitions"))
        .and(body_json(json!({
            "transition": {"id": "11"},
            "update": {"comment": [{"add": {"body": "on it"}}]},
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let config = writable("");
    let out = run_ok(args(
        &server,
        &config,
        &[
            "jira",
            "issue",
            "transition",
            "ABC-1",
            "in progress",
            "--comment",
            "on it",
        ],
    ))
    .await;
    assert_eq!(out, json!({"status": 204}));

    let err = run_err(
        args(
            &server,
            &config,
            &["jira", "issue", "transition", "ABC-1", "Reopen"],
        ),
        &[],
    )
    .await;
    assert!(err.contains("Start Progress (11, to In Progress)"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn confluence_update_bumps_the_version() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rest/api/content/123"))
        .and(query_param("expand", "version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "123", "type": "page", "title": "Notes", "version": {"number": 4}
        })))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/rest/api/content/123"))
        .and(body_json(json!({
            "type": "page",
            "title": "Notes",
            "version": {"number": 5, "minorEdit": true},
            "body": {"storage": {"value": "<p>new</p>", "representation": "storage"}},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "123"})))
        .expect(1)
        .mount(&server)
        .await;
    let config = writable("");
    let out = run_ok(args(
        &server,
        &config,
        &[
            "confluence",
            "content",
            "update",
            "123",
            "--body",
            "<p>new</p>",
            "--minor-edit",
        ],
    ))
    .await;
    assert_eq!(out, json!({"id": "123"}));
}

#[tokio::test(flavor = "multi_thread")]
async fn confluence_page_out_of_scope_is_not_written() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rest/api/content/123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "123", "type": "page", "space": {"key": "HR"}
        })))
        .mount(&server)
        .await;
    Mock::given(|req: &Request| req.method != wiremock::http::Method::GET)
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let config = writable("\n[confluence.scope]\nspaces = [\"DEV\"]\n");
    let err = run_err(
        args(
            &server,
            &config,
            &["confluence", "content", "delete", "123"],
        ),
        &[],
    )
    .await;
    assert!(err.contains("`HR` is not allowed"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn bitbucket_merge_sends_the_current_version() {
    let server = MockServer::start().await;
    let pr = "/rest/api/latest/projects/PROJ/repos/app/pull-requests/7";
    Mock::given(method("GET"))
        .and(path(pr))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 7, "version": 3})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{pr}/merge")))
        .and(query_param("version", "3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"state": "MERGED"})))
        .expect(1)
        .mount(&server)
        .await;
    let config = writable("");
    let out = run_ok(args(
        &server,
        &config,
        &["bitbucket", "pull-request", "merge", "PROJ", "app", "7"],
    ))
    .await;
    assert_eq!(out["state"], "MERGED");
}

#[tokio::test(flavor = "multi_thread")]
async fn bitbucket_pull_request_targets_the_default_branch() {
    let server = MockServer::start().await;
    let repo = "/rest/api/latest/projects/PROJ/repos/app";
    Mock::given(method("GET"))
        .and(path(format!("{repo}/branches/default")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "refs/heads/develop"})))
        .mount(&server)
        .await;
    let repository = json!({"slug": "app", "project": {"key": "PROJ"}});
    Mock::given(method("POST"))
        .and(path(format!("{repo}/pull-requests")))
        .and(body_json(json!({
            "title": "Add x",
            "fromRef": {"id": "refs/heads/feature/x", "repository": repository},
            "toRef": {"id": "refs/heads/develop", "repository": repository},
            "reviewers": [{"user": {"name": "bob"}}],
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 8})))
        .expect(1)
        .mount(&server)
        .await;
    let config = writable("");
    let out = run_ok(args(
        &server,
        &config,
        &[
            "bitbucket",
            "pull-request",
            "create",
            "PROJ",
            "app",
            "--from",
            "feature/x",
            "--title",
            "Add x",
            "--reviewer",
            "bob",
        ],
    ))
    .await;
    assert_eq!(out["id"], 8);
}

#[test]
fn help_marks_write_commands() {
    atlassian()
        .args(["jira", "issue", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[write] Create an issue"));
}

// ---------- Zephyr Scale ----------

#[tokio::test(flavor = "multi_thread")]
async fn zephyr_writes_are_read_only_by_default() {
    let server = MockServer::start().await;
    forbid_requests(&server).await;
    let config = TestConfig::new();
    let err = run_err(
        args(
            &server,
            &config,
            &[
                "zephyr",
                "test-run",
                "add-result",
                "ABC-R1",
                "ABC-T1",
                "--status",
                "Pass",
            ],
        ),
        &[],
    )
    .await;
    assert!(err.contains("read-only"), "{err}");
    assert!(
        err.contains("POST /rest/atm/1.0/testrun/ABC-R1/testcase/ABC-T1/testresult"),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn zephyr_result_is_recorded() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(
            "/rest/atm/1.0/testrun/ABC-R1/testcase/ABC-T1/testresult",
        ))
        .and(header("authorization", expected_auth().as_str()))
        .and(body_json(json!({"status": "Fail", "comment": "broken"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 7})))
        .expect(1)
        .mount(&server)
        .await;
    let config = writable("");
    let out = run_ok(args(
        &server,
        &config,
        &[
            "zephyr",
            "test-run",
            "add-result",
            "ABC-R1",
            "ABC-T1",
            "--status",
            "Fail",
            "--comment",
            "broken",
        ],
    ))
    .await;
    assert_eq!(out, json!({"id": 7}));
}

#[tokio::test(flavor = "multi_thread")]
async fn zephyr_writes_check_every_key_against_the_scope() {
    let server = MockServer::start().await;
    forbid_requests(&server).await;
    let config = writable("\n[jira.scope]\nprojects = [\"ABC\"]\n");
    for rest in [
        &[
            "zephyr",
            "test-run",
            "add-result",
            "ABC-R1",
            "XYZ-T1",
            "--status",
            "Pass",
        ][..],
        &[
            "zephyr",
            "test-run",
            "create",
            "--project",
            "ABC",
            "--name",
            "n",
            "--test-case",
            "XYZ-T1",
        ],
        &[
            "zephyr",
            "test-case",
            "create",
            "--project",
            "ABC",
            "--name",
            "n",
            "--issue",
            "XYZ-1",
        ],
        &["zephyr", "test-case", "delete", "XYZ-T1"],
    ] {
        let err = run_err(args(&server, &config, rest), &[]).await;
        assert!(err.contains("blocked by scope"), "{rest:?}: {err}");
        assert!(err.contains("XYZ"), "{rest:?}: {err}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn zephyr_search_all_pages_until_a_short_page() {
    let server = MockServer::start().await;
    for (start, items) in [
        ("0", json!([{"key": "ABC-T1"}, {"key": "ABC-T2"}])),
        ("2", json!([{"key": "ABC-T3"}])),
    ] {
        Mock::given(method("GET"))
            .and(path("/rest/atm/1.0/testcase/search"))
            .and(query_param("query", r#"projectKey = "ABC""#))
            .and(query_param("startAt", start))
            .and(query_param("maxResults", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(items))
            .expect(1)
            .mount(&server)
            .await;
    }
    let config = TestConfig::new();
    let out = run_ok(args(
        &server,
        &config,
        &[
            "zephyr",
            "test-case",
            "search",
            "--project",
            "ABC",
            "--all",
            "--limit",
            "2",
        ],
    ))
    .await;
    assert_eq!(
        out,
        json!([{"key": "ABC-T1"}, {"key": "ABC-T2"}, {"key": "ABC-T3"}])
    );
}
