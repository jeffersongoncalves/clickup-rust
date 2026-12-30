use mockito::{Matcher, Server};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A fresh, empty home dir per test.
fn home(test: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("clickup-rust-{test}-{n}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `clickup` against the mock server. `token` None leaves it unset.
fn run(
    server: &Server,
    home: &Path,
    token: Option<&str>,
    args: &[&str],
    stdin: &str,
) -> (i32, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clickup"));
    command
        .args(args)
        .env("HOME", home)
        .env("CLICKUP_API_URL", server.url())
        .env("COLUMNS", "100")
        .env("TZ", "UTC")
        .env("BROWSER", "clickup-rust-test-no-browser")
        .env_remove("CLICKUP_TOKEN")
        .env_remove("CLICKUP_WORKSPACE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if let Some(token) = token {
        command
            .env("CLICKUP_TOKEN", token)
            .env("CLICKUP_WORKSPACE", "900");
    }
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn clickup(server: &Server, args: &[&str]) -> (i32, String) {
    run(server, &home("cmd"), Some("pk_test"), args, "")
}

fn user_mock(server: &mut Server) -> mockito::Mock {
    server
        .mock("GET", "/v2/user")
        .match_header("authorization", "pk_test")
        .with_body(
            json!({"user": {"id": 42, "username": "jeff", "email": "j@example.com"}}).to_string(),
        )
        .create()
}

#[test]
fn needs_a_token() {
    let server = Server::new();
    let (code, out) = run(&server, &home("none"), None, &["me"], "");
    assert_eq!(code, 1);
    assert!(out.contains("Not authenticated."), "{out}");
}

#[test]
fn saves_the_token_and_the_only_workspace() {
    let mut server = Server::new();
    user_mock(&mut server);
    server
        .mock("GET", "/v2/team")
        .with_body(json!({"teams": [{"id": "900", "name": "Acme", "members": []}]}).to_string())
        .create();
    let home = home("auth");
    let (code, out) = run(
        &server,
        &home,
        None,
        &["auth:save", "-n", "--token", "pk_test"],
        "",
    );
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Logged in as jeff, workspace 900."), "{out}");
    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.join(".clickup").join("config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved, json!({"token": "pk_test", "workspace_id": "900"}));

    let (code, out) = run(&server, &home, None, &["auth:show"], "");
    assert_eq!(code, 0);
    assert!(out.contains("| Workspace | 900"), "{out}");
}

#[test]
fn lists_my_tasks_across_the_workspace() {
    let mut server = Server::new();
    user_mock(&mut server);
    let tasks = server
        .mock("GET", "/v2/team/900/task")
        .match_query(Matcher::AllOf(vec![
            Matcher::UrlEncoded("assignees[]".into(), "42".into()),
            Matcher::UrlEncoded("statuses[]".into(), "in progress".into()),
            Matcher::UrlEncoded("page".into(), "0".into()),
        ]))
        .with_body(
            json!({"tasks": [{
                "id": "86abc", "custom_id": "DEV-7", "name": "Fix login",
                "status": {"status": "in progress"},
                "assignees": [{"username": "jeff"}],
                "priority": {"priority": "high"},
                "due_date": "1797206400000"
            }]})
            .to_string(),
        )
        .create();
    let (code, out) = clickup(&server, &["tasks", "--me", "--status", "in progress"]);
    tasks.assert();
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("| DEV-7 | Fix login | in progress | jeff"),
        "{out}"
    );
    assert!(out.contains("| high     | 2026-12-14 |"), "{out}");
}

#[test]
fn shows_a_task_by_custom_id_with_comments() {
    let mut server = Server::new();
    server
        .mock("GET", "/v2/task/DEV-7")
        .match_query(Matcher::AllOf(vec![
            Matcher::UrlEncoded("custom_task_ids".into(), "true".into()),
            Matcher::UrlEncoded("team_id".into(), "900".into()),
            Matcher::UrlEncoded("include_markdown_description".into(), "true".into()),
        ]))
        .with_body(
            json!({
                "id": "86abc", "custom_id": "DEV-7", "name": "Fix login",
                "status": {"status": "open"}, "list": {"name": "Backlog"},
                "markdown_description": "## Steps\n\n- open the app",
                "url": "https://app.clickup.com/t/86abc",
                "subtasks": [{"id": "86sub", "name": "Write test", "status": {"status": "open"}}]
            })
            .to_string(),
        )
        .create();
    server
        .mock("GET", "/v2/task/DEV-7/comment")
        .match_query(Matcher::UrlEncoded("custom_task_ids".into(), "true".into()))
        .with_body(
            json!({"comments": [{"id": "458", "comment_text": "Looks good", "user": {"username": "ana"}, "date": "1797206400000"}]})
                .to_string(),
        )
        .create();
    let (code, out) = clickup(&server, &["task", "DEV-7", "--comments"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("| List      | Backlog"), "{out}");
    assert!(out.contains("## Steps\n\n- open the app"), "{out}");
    assert!(out.contains("| 86sub | Write test"), "{out}");
    assert!(out.contains("ana 2026-12-14 #458"), "{out}");
    assert!(out.contains("  Looks good"), "{out}");
}

#[test]
fn creates_and_updates_tasks() {
    let mut server = Server::new();
    user_mock(&mut server);
    let create = server
        .mock("POST", "/v2/list/123/task")
        .match_body(Matcher::Json(json!({
            "name": "New page",
            "markdown_content": "From **stdin**",
            "priority": 1,
            "assignees": [42],
            "due_date": 1_797_220_800_000_i64
        })))
        .with_body(json!({"id": "86new", "url": "https://app.clickup.com/t/86new"}).to_string())
        .create();
    let (code, out) = run(
        &server,
        &home("create"),
        Some("pk_test"),
        &[
            "task:create",
            "--list",
            "123",
            "--name",
            "New page",
            "--content",
            "-",
            "--priority",
            "urgent",
            "--assignee",
            "me",
            "--due",
            "2026-12-14",
        ],
        "From **stdin**",
    );
    create.assert();
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("Task 86new created: https://app.clickup.com/t/86new"),
        "{out}"
    );

    let update = server
        .mock("PUT", "/v2/task/86new")
        .match_body(Matcher::Json(json!({
            "status": "done",
            "assignees": {"add": [7], "rem": [42]}
        })))
        .with_body("{}")
        .create();
    let (code, out) = clickup(
        &server,
        &[
            "task:update",
            "86new",
            "--status",
            "done",
            "--assign",
            "7",
            "--unassign",
            "me",
        ],
    );
    update.assert();
    assert_eq!(code, 0, "{out}");

    let (code, out) = clickup(&server, &["task:update", "86new"]);
    assert_eq!(code, 1);
    assert!(out.contains("Nothing to update."), "{out}");
}

#[test]
fn comments_from_an_argument() {
    let mut server = Server::new();
    let comment = server
        .mock("POST", "/v2/task/86abc/comment")
        .match_body(Matcher::Json(
            json!({"comment_text": "Shipped", "notify_all": true}),
        ))
        .with_body(json!({"id": "1", "hist_id": "h", "date": 1}).to_string())
        .create();
    let (code, out) = clickup(&server, &["comment", "86abc", "Shipped", "--notify"]);
    comment.assert();
    assert_eq!(code, 0, "{out}");
}

#[test]
fn edits_a_comment() {
    let mut server = Server::new();
    let edit = server
        .mock("PUT", "/v2/comment/458")
        .match_body(Matcher::Json(json!({"comment_text": "Shipped in 1.2"})))
        .with_body("{}")
        .expect(3)
        .create();
    let (code, out) = clickup(&server, &["comment:edit", "458", "Shipped in 1.2"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Comment 458 updated."), "{out}");

    let (code, out) = run(
        &server,
        &home("edit"),
        Some("pk_test"),
        &["comment:edit", "458", "-"],
        "Shipped in 1.2",
    );
    assert_eq!(code, 0, "{out}");

    let file = home("edit-file").join("notes.txt");
    std::fs::write(&file, "Shipped in 1.2").unwrap();
    let file = file.to_str().unwrap();
    let (code, out) = clickup(&server, &["comment:edit", "458", "--file", file]);
    assert_eq!(code, 0, "{out}");

    // Two sources: rejected before anything is sent.
    for (flag, value) in [("--file", file), ("--content", "Shipped in 1.2")] {
        let (code, _) = clickup(
            &server,
            &["comment:edit", "458", "Shipped in 1.2", flag, value],
        );
        assert_eq!(code, 1, "{flag}");
    }
    edit.assert();

    let (code, out) = clickup(&server, &["comment:edit", "458"]);
    assert_eq!(code, 1);
    assert!(out.contains("The comment is empty."), "{out}");
}

#[test]
fn mentions_members_in_comments() {
    let mut server = Server::new();
    server
        .mock("GET", "/v2/team")
        .with_body(
            json!({"teams": [
                {"id": "900", "members": [
                    {"user": {"id": 7, "username": "Ana Silva", "email": "ana@example.com"}}
                ]},
                {"id": "901", "members": [
                    {"user": {"id": 8, "username": "bob", "email": "bob@example.com"}}
                ]}
            ]})
            .to_string(),
        )
        .create();
    let create = server
        .mock("POST", "/v2/task/86abc/comment")
        .match_body(Matcher::Json(json!({
            "comment": [
                {"text": "Review, "},
                {"type": "tag", "user": {"id": 7}},
                {"text": " and @bob"}
            ],
            "notify_all": false
        })))
        .with_body("{}")
        .create();
    // bob is only in another workspace.
    let (code, out) = clickup(
        &server,
        &["comment", "86abc", "Review, @[Ana Silva] and @bob"],
    );
    create.assert();
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("No member matches \"@bob\""), "{out}");

    let edit = server
        .mock("PUT", "/v2/comment/458")
        .match_body(Matcher::Json(
            json!({"comment": [{"type": "tag", "user": {"id": 7}}, {"text": " done"}]}),
        ))
        .with_body("{}")
        .create();
    let (code, out) = clickup(&server, &["comment:edit", "458", "@ana@example.com done"]);
    edit.assert();
    assert_eq!(code, 0, "{out}");

    let plain = server
        .mock("PUT", "/v2/comment/459")
        .match_body(Matcher::Json(json!({"comment_text": "Hi @bob"})))
        .with_body("{}")
        .create();
    let (code, out) = clickup(&server, &["comment:edit", "459", "Hi @bob", "--json"]);
    plain.assert();
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.trim(), "{}");
}

#[test]
fn writes_docs_and_pages() {
    let mut server = Server::new();
    let doc = server
        .mock("POST", "/v3/workspaces/900/docs")
        .match_body(Matcher::Json(json!({
            "name": "Release notes",
            "create_page": false,
            "parent": {"id": "555", "type": "LIST"}
        })))
        .with_body(json!({"id": "doc1", "name": "Release notes"}).to_string())
        .create();
    let page = server
        .mock("POST", "/v3/workspaces/900/docs/doc1/pages")
        .match_body(Matcher::Json(json!({
            "name": "Release notes",
            "content": "# 1.0\n",
            "content_format": "text/md"
        })))
        .with_body(json!({"id": "page1"}).to_string())
        .create();
    let dir = home("doc");
    std::fs::write(dir.join("notes.md"), "# 1.0\n").unwrap();
    let file = dir.join("notes.md");
    let (code, out) = clickup(
        &server,
        &[
            "doc:create",
            "--name",
            "Release notes",
            "--parent-type",
            "list",
            "--parent-id",
            "555",
            "--file",
            file.to_str().unwrap(),
        ],
    );
    doc.assert();
    page.assert();
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Doc doc1 created."), "{out}");
    assert!(out.contains("Page: page1"), "{out}");

    let edit = server
        .mock("PUT", "/v3/workspaces/900/docs/doc1/pages/page1")
        .match_body(Matcher::Json(json!({
            "content": "- one more",
            "content_edit_mode": "append",
            "content_format": "text/md"
        })))
        .with_body("{}")
        .create();
    let (code, out) = clickup(
        &server,
        &[
            "page:edit",
            "doc1",
            "page1",
            "--mode",
            "append",
            "--content",
            "- one more",
        ],
    );
    edit.assert();
    assert_eq!(code, 0, "{out}");

    server
        .mock("GET", "/v3/workspaces/900/docs/doc1/pages/page1")
        .match_query(Matcher::UrlEncoded(
            "content_format".into(),
            "text/md".into(),
        ))
        .with_body(json!({"id": "page1", "content": "# 1.0\n\n- one more"}).to_string())
        .create();
    let (code, out) = clickup(&server, &["page", "doc1", "page1"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out, "# 1.0\n\n- one more\n");
}

#[test]
fn shows_a_doc_with_its_page_tree() {
    let mut server = Server::new();
    server
        .mock("GET", "/v3/workspaces/900/docs/doc1")
        .with_body(
            json!({"id": "doc1", "name": "Handbook", "parent": {"id": "77", "type": 4}})
                .to_string(),
        )
        .create();
    server
        .mock("GET", "/v3/workspaces/900/docs/doc1/page_listing")
        .with_body(
            json!([{"id": "p1", "name": "Intro", "pages": [{"id": "p2", "name": "Setup", "pages": []}]}])
                .to_string(),
        )
        .create();
    let (code, out) = clickup(&server, &["doc", "doc1"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("| Parent  | SPACE 77"), "{out}");
    assert!(out.contains("  - Intro p1\n    - Setup p2"), "{out}");
}

#[test]
fn prints_raw_json_and_api_errors() {
    let mut server = Server::new();
    server
        .mock("GET", "/v2/list/1")
        .with_body(json!({"statuses": [{"status": "open", "type": "open"}]}).to_string())
        .create();
    let (code, out) = clickup(&server, &["statuses", "1", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out).unwrap(),
        json!([{"status": "open", "type": "open"}])
    );

    server
        .mock("GET", "/v2/task/nope")
        .match_query(Matcher::Any)
        .with_status(404)
        .with_body(json!({"err": "Task not found", "ECODE": "ITEM_013"}).to_string())
        .create();
    let (code, out) = clickup(&server, &["task", "nope"]);
    assert_eq!(code, 1);
    assert!(out.contains("ERROR  Task not found (ITEM_013)."), "{out}");
}
