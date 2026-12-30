mod clickup;
mod mention;
mod out;
mod prompt;

use clap::{CommandFactory, Parser, Subcommand};
use clickup::{Client, Credentials, date_to_ms, ms_to_date};
use out::Out;
use prompt::Prompt;
use serde_json::{Map, Value, json};
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

const REPO_OWNER: &str = "jeffersongoncalves";
const REPO_NAME: &str = "clickup-rust";

/// ClickUp from the terminal: read and update tasks, comment, and write Docs.
#[derive(Parser)]
#[command(name = "clickup", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Print the raw API response as JSON
    #[arg(long, global = true)]
    json: bool,
    /// Workspace id for this call (overrides the saved one and CLICKUP_WORKSPACE)
    #[arg(short = 'w', long, global = true)]
    workspace: Option<String>,
    /// Do not ask any interactive question
    #[arg(short = 'n', long, global = true)]
    no_interaction: bool,
    /// Force ANSI output
    #[arg(long, global = true, hide = true)]
    ansi: bool,
    /// Disable ANSI output
    #[arg(long, global = true, hide = true)]
    no_ansi: bool,
}

/// Text for a task description or Doc page: `--content`, a file, or
/// stdin (`--content -` or `--file -`).
#[derive(clap::Args, Default)]
struct Content {
    /// Markdown text ("-" reads stdin)
    #[arg(long, allow_hyphen_values = true)]
    content: Option<String>,
    /// Read the markdown from a file ("-" reads stdin)
    #[arg(long)]
    file: Option<PathBuf>,
}

// Same sources as `Content` plus a positional, but plain text: ClickUp does
// not render markdown in `comment_text`.
#[derive(clap::Args)]
struct CommentText {
    /// Comment text, plain, not markdown ("-" reads stdin)
    #[arg(allow_hyphen_values = true, conflicts_with_all = ["content", "file"])]
    text: Option<String>,
    /// Plain text ("-" reads stdin)
    #[arg(long, allow_hyphen_values = true)]
    content: Option<String>,
    /// Read the plain text from a file ("-" reads stdin)
    #[arg(long)]
    file: Option<PathBuf>,
}

impl CommentText {
    fn read(self) -> Result<String, String> {
        let content = match self.text {
            Some(text) => Content {
                content: Some(text),
                file: None,
            },
            None => Content {
                content: self.content,
                file: self.file,
            },
        };
        let text = read_content(content)?.unwrap_or_default();
        if text.trim().is_empty() {
            return Err("The comment is empty.".into());
        }
        Ok(text)
    }
}

#[derive(Subcommand)]
enum Command {
    /// Save the API token (and default workspace)
    #[command(name = "auth:save")]
    AuthSave {
        /// Personal API token (pk_...)
        #[arg(long)]
        token: Option<String>,
    },
    /// Show the saved credentials
    #[command(name = "auth:show")]
    AuthShow,
    /// Remove the saved credentials
    #[command(name = "auth:clear")]
    AuthClear,
    /// Show the authenticated user
    Me,
    /// List the workspaces the token can see
    Workspaces,
    /// List the spaces of the workspace
    Spaces {
        /// Include archived spaces
        #[arg(long)]
        archived: bool,
    },
    /// List the folders of a space
    Folders {
        space: String,
        #[arg(long)]
        archived: bool,
    },
    /// List the lists of a folder, or the folderless lists of a space
    Lists {
        #[arg(long, conflicts_with = "space", required_unless_present = "space")]
        folder: Option<String>,
        #[arg(long)]
        space: Option<String>,
        #[arg(long)]
        archived: bool,
    },
    /// Show the statuses a list's tasks can take
    Statuses { list: String },
    /// List the members of a list
    Members { list: String },
    /// List tasks of a list, or across the workspace
    Tasks {
        /// Only tasks of this list
        #[arg(long)]
        list: Option<String>,
        /// Only tasks of this space (workspace search)
        #[arg(long, conflicts_with = "list")]
        space: Option<String>,
        /// Status name (repeatable)
        #[arg(long)]
        status: Vec<String>,
        /// Assignee user id (repeatable)
        #[arg(long)]
        assignee: Vec<String>,
        /// Only tasks assigned to me
        #[arg(long)]
        me: bool,
        /// Tag (repeatable)
        #[arg(long)]
        tag: Vec<String>,
        /// Include closed tasks
        #[arg(long)]
        closed: bool,
        /// Include subtasks
        #[arg(long)]
        subtasks: bool,
        /// Page to read (100 tasks per page, starting at 0)
        #[arg(long, default_value_t = 0)]
        page: u32,
    },
    /// Show a task (id or custom id like DEV-123)
    Task {
        id: String,
        /// Also print the comments
        #[arg(long)]
        comments: bool,
    },
    /// Create a task in a list
    #[command(name = "task:create")]
    TaskCreate {
        #[arg(long)]
        list: String,
        #[arg(long)]
        name: String,
        #[command(flatten)]
        description: Content,
        #[arg(long)]
        status: Option<String>,
        /// urgent, high, normal, low (or 1-4)
        #[arg(long)]
        priority: Option<String>,
        /// Assignee user id or "me" (repeatable)
        #[arg(long)]
        assignee: Vec<String>,
        #[arg(long)]
        tag: Vec<String>,
        /// Due date, YYYY-MM-DD
        #[arg(long)]
        due: Option<String>,
        /// Parent task id (creates a subtask)
        #[arg(long)]
        parent: Option<String>,
    },
    /// Update a task
    #[command(name = "task:update")]
    TaskUpdate {
        id: String,
        #[arg(long)]
        name: Option<String>,
        /// New description (replaces the old one)
        #[command(flatten)]
        description: Content,
        #[arg(long)]
        status: Option<String>,
        /// urgent, high, normal, low (or 1-4)
        #[arg(long)]
        priority: Option<String>,
        /// Add an assignee: user id or "me" (repeatable)
        #[arg(long)]
        assign: Vec<String>,
        /// Remove an assignee: user id or "me" (repeatable)
        #[arg(long)]
        unassign: Vec<String>,
        /// Due date, YYYY-MM-DD
        #[arg(long)]
        due: Option<String>,
    },
    /// Delete a task
    #[command(name = "task:delete")]
    TaskDelete { id: String },
    /// List the comments of a task, with their ids
    Comments { task: String },
    /// Comment on a task (plain text plus @username, @email or @[Full Name] mentions)
    Comment {
        task: String,
        #[command(flatten)]
        body: CommentText,
        /// Notify everyone watching the task
        #[arg(long)]
        notify: bool,
    },
    /// Replace the text of a comment (plain text plus mentions, as in `comment`)
    #[command(name = "comment:edit")]
    CommentEdit {
        /// Comment id, as shown by `comments`
        id: String,
        #[command(flatten)]
        body: CommentText,
    },
    /// List the Docs of the workspace
    Docs {
        /// Parent id (with --parent-type)
        #[arg(long, requires = "parent_type")]
        parent_id: Option<String>,
        /// SPACE, FOLDER, LIST, TASK, EVERYTHING or WORKSPACE
        #[arg(long, requires = "parent_id")]
        parent_type: Option<String>,
        /// Cursor from a previous page
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Show a Doc and its page tree
    Doc { id: String },
    /// Create a Doc (with a first page when content is given)
    #[command(name = "doc:create")]
    DocCreate {
        #[arg(long)]
        name: String,
        /// SPACE, FOLDER, LIST, TASK, EVERYTHING or WORKSPACE
        #[arg(long, requires = "parent_id")]
        parent_type: Option<String>,
        #[arg(long, requires = "parent_type")]
        parent_id: Option<String>,
        /// PUBLIC, PRIVATE, PERSONAL or HIDDEN
        #[arg(long)]
        visibility: Option<String>,
        /// Name of the first page (defaults to the Doc name)
        #[arg(long)]
        page_name: Option<String>,
        #[command(flatten)]
        body: Content,
    },
    /// Print a Doc page as markdown
    Page { doc: String, page: String },
    /// Add a page to a Doc
    #[command(name = "page:create")]
    PageCreate {
        doc: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        sub_title: Option<String>,
        /// Create it under this page
        #[arg(long)]
        parent_page: Option<String>,
        #[command(flatten)]
        body: Content,
    },
    /// Edit a Doc page: replace, append to or prepend to its content
    #[command(name = "page:edit")]
    PageEdit {
        doc: String,
        page: String,
        #[arg(long)]
        name: Option<String>,
        /// replace, append or prepend
        #[arg(long, default_value = "replace")]
        mode: String,
        #[command(flatten)]
        body: Content,
    },
    /// Open a task in the browser
    Open { task: String },
    /// Update the clickup CLI to the latest version
    SelfUpdate {
        /// Only check for updates without installing
        #[arg(long)]
        check: bool,
    },
}

/// Ok(false) is a handled failure (message already printed), Err an error
/// message the caller prints.
type Outcome = Result<bool, String>;

struct Ctx<'a> {
    out: &'a Out,
    prompt: &'a Prompt,
    json: bool,
    workspace: Option<String>,
}

impl Ctx<'_> {
    fn client(&self) -> Result<Client, String> {
        let mut client = Client::new()?;
        if self.workspace.is_some() {
            client.workspace.clone_from(&self.workspace);
        }
        Ok(client)
    }

    /// `--json`: print the response and stop.
    fn raw(&self, value: &Value) -> bool {
        if self.json {
            println!(
                "{}",
                serde_json::to_string_pretty(value).unwrap_or_default()
            );
        }
        self.json
    }
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return ExitCode::from(if e.use_stderr() { 1 } else { 0 });
        }
    };
    let force_color = match (cli.ansi, cli.no_ansi) {
        (_, true) => Some(false),
        (true, _) => Some(true),
        _ => None,
    };
    let out = Out::new(force_color);
    let Some(command) = cli.command else {
        let _ = Cli::command().print_help();
        return ExitCode::SUCCESS;
    };
    let prompt = Prompt {
        interactive: !cli.no_interaction,
    };
    let ctx = Ctx {
        out: &out,
        prompt: &prompt,
        json: cli.json,
        workspace: cli.workspace,
    };
    match run(&ctx, command) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            out.error(&e);
            ExitCode::FAILURE
        }
    }
}

fn run(ctx: &Ctx, command: Command) -> Outcome {
    let out = ctx.out;
    match command {
        Command::AuthSave { token } => auth_save(ctx, token),
        Command::AuthShow => {
            let Some(saved) = Credentials::saved() else {
                return Err("No credentials found. Run \"clickup auth:save\" first.".into());
            };
            out.table(
                &["Field", "Value"],
                &[
                    row(&["Token", &mask(&saved.token)]),
                    row(&["Workspace", saved.workspace.as_deref().unwrap_or("-")]),
                    row(&["Config", &clickup::config_path().display().to_string()]),
                ],
            );
            Ok(true)
        }
        Command::AuthClear => {
            match std::fs::remove_file(clickup::config_path()) {
                Ok(()) => out.info("Credentials removed."),
                Err(_) => out.warn("No credentials to remove."),
            }
            Ok(true)
        }
        Command::Me => {
            let user = ctx.client()?.get("/v2/user", &[])?;
            if ctx.raw(&user) {
                return Ok(true);
            }
            let user = &user["user"];
            out.table(
                &["Field", "Value"],
                &[
                    row(&["ID", &s(user, "id")]),
                    row(&["Username", &s(user, "username")]),
                    row(&["Email", &s(user, "email")]),
                    row(&["Timezone", &s(user, "timezone")]),
                ],
            );
            Ok(true)
        }
        Command::Workspaces => {
            let client = ctx.client()?;
            let teams = client.get("/v2/team", &[])?;
            if ctx.raw(&teams) {
                return Ok(true);
            }
            let rows: Vec<Vec<String>> = items(&teams, "teams")
                .iter()
                .map(|t| {
                    let id = s(t, "id");
                    let mark = if client.workspace.as_deref() == Some(id.as_str()) {
                        " <fg=green>(default)</>"
                    } else {
                        ""
                    };
                    vec![
                        format!("{id}{mark}"),
                        s(t, "name"),
                        items(t, "members").len().to_string(),
                    ]
                })
                .collect();
            out.table(&["ID", "Name", "Members"], &rows);
            Ok(true)
        }
        Command::Spaces { archived } => {
            let client = ctx.client()?;
            let path = format!("/v2/team/{}/space", client.workspace()?);
            let spaces = client.get(&path, &[("archived", archived.to_string())])?;
            if ctx.raw(&spaces) {
                return Ok(true);
            }
            id_name_table(out, items(&spaces, "spaces"), "No spaces found.");
            Ok(true)
        }
        Command::Folders { space, archived } => {
            let client = ctx.client()?;
            let folders = client.get(
                &format!("/v2/space/{space}/folder"),
                &[("archived", archived.to_string())],
            )?;
            if ctx.raw(&folders) {
                return Ok(true);
            }
            let rows: Vec<Vec<String>> = items(&folders, "folders")
                .iter()
                .map(|f| {
                    let lists: Vec<String> = items(f, "lists")
                        .iter()
                        .map(|l| format!("{} ({})", s(l, "name"), s(l, "id")))
                        .collect();
                    vec![s(f, "id"), s(f, "name"), lists.join("\n")]
                })
                .collect();
            if rows.is_empty() {
                out.warn("No folders found.");
            } else {
                out.table(&["ID", "Name", "Lists"], &rows);
            }
            Ok(true)
        }
        Command::Lists {
            folder,
            space,
            archived,
        } => {
            let client = ctx.client()?;
            let path = match (folder, space) {
                (Some(folder), _) => format!("/v2/folder/{folder}/list"),
                (None, Some(space)) => format!("/v2/space/{space}/list"),
                (None, None) => unreachable!("clap requires --folder or --space"),
            };
            let lists = client.get(&path, &[("archived", archived.to_string())])?;
            if ctx.raw(&lists) {
                return Ok(true);
            }
            let rows: Vec<Vec<String>> = items(&lists, "lists")
                .iter()
                .map(|l| vec![s(l, "id"), s(l, "name"), s(l, "task_count")])
                .collect();
            if rows.is_empty() {
                out.warn("No lists found.");
            } else {
                out.table(&["ID", "Name", "Tasks"], &rows);
            }
            Ok(true)
        }
        Command::Statuses { list } => {
            let list = ctx.client()?.get(&format!("/v2/list/{list}"), &[])?;
            if ctx.raw(&list["statuses"]) {
                return Ok(true);
            }
            let rows: Vec<Vec<String>> = items(&list, "statuses")
                .iter()
                .map(|st| vec![s(st, "status"), s(st, "type"), s(st, "color")])
                .collect();
            out.table(&["Status", "Type", "Color"], &rows);
            Ok(true)
        }
        Command::Members { list } => {
            let members = ctx.client()?.get(&format!("/v2/list/{list}/member"), &[])?;
            if ctx.raw(&members) {
                return Ok(true);
            }
            let rows: Vec<Vec<String>> = items(&members, "members")
                .iter()
                .map(|m| vec![s(m, "id"), s(m, "username"), s(m, "email")])
                .collect();
            out.table(&["ID", "Username", "Email"], &rows);
            Ok(true)
        }
        Command::Tasks {
            list,
            space,
            status,
            mut assignee,
            me,
            tag,
            closed,
            subtasks,
            page,
        } => {
            let client = ctx.client()?;
            if me {
                assignee.push(me_id(&client)?);
            }
            let mut query: Vec<(&str, String)> = vec![
                ("page", page.to_string()),
                ("include_closed", closed.to_string()),
                ("subtasks", subtasks.to_string()),
            ];
            query.extend(status.into_iter().map(|v| ("statuses[]", v)));
            query.extend(assignee.into_iter().map(|v| ("assignees[]", v)));
            query.extend(tag.into_iter().map(|v| ("tags[]", v)));
            let path = match &list {
                Some(list) => format!("/v2/list/{list}/task"),
                None => {
                    if let Some(space) = space {
                        query.push(("space_ids[]", space));
                    }
                    format!("/v2/team/{}/task", client.workspace()?)
                }
            };
            let tasks = client.get(&path, &query)?;
            if ctx.raw(&tasks) {
                return Ok(true);
            }
            let tasks = items(&tasks, "tasks");
            if tasks.is_empty() {
                out.warn("No tasks found.");
                return Ok(true);
            }
            let rows: Vec<Vec<String>> = tasks.iter().map(task_row).collect();
            out.table(
                &["ID", "Name", "Status", "Assignees", "Priority", "Due"],
                &rows,
            );
            if tasks.len() == 100 {
                out.line(&format!("  <fg=gray>More tasks: --page {}</>", page + 1));
            }
            Ok(true)
        }
        Command::Task { id, comments } => {
            let client = ctx.client()?;
            let mut query = client.task_query(&id)?;
            query.push(("include_markdown_description", "true".into()));
            query.push(("include_subtasks", "true".into()));
            let task = client.get(&format!("/v2/task/{id}"), &query)?;
            let comments = if comments {
                Some(client.get(&format!("/v2/task/{id}/comment"), &client.task_query(&id)?)?)
            } else {
                None
            };
            if ctx.json {
                let mut all = task.clone();
                if let (Some(c), Value::Object(o)) = (&comments, &mut all) {
                    o.insert("comments".into(), c["comments"].clone());
                }
                ctx.raw(&all);
                return Ok(true);
            }
            show_task(out, &task);
            if let Some(comments) = comments {
                print_comments(out, &comments);
            }
            Ok(true)
        }
        Command::TaskCreate {
            list,
            name,
            description,
            status,
            priority,
            assignee,
            tag,
            due,
            parent,
        } => {
            let client = ctx.client()?;
            let mut body = Map::new();
            body.insert("name".into(), json!(name));
            if let Some(text) = read_content(description)? {
                body.insert("markdown_content".into(), json!(text));
            }
            if let Some(status) = status {
                body.insert("status".into(), json!(status));
            }
            if let Some(priority) = priority {
                body.insert("priority".into(), json!(priority_number(&priority)?));
            }
            if !assignee.is_empty() {
                body.insert("assignees".into(), json!(user_ids(&client, &assignee)?));
            }
            if !tag.is_empty() {
                body.insert("tags".into(), json!(tag));
            }
            if let Some(due) = due {
                body.insert("due_date".into(), json!(date_to_ms(&due)?));
            }
            if let Some(parent) = parent {
                body.insert("parent".into(), json!(parent));
            }
            let task = client.post(&format!("/v2/list/{list}/task"), &[], &Value::Object(body))?;
            if ctx.raw(&task) {
                return Ok(true);
            }
            out.info(&format!(
                "Task <comment>{}</comment> created: {}",
                s(&task, "id"),
                s(&task, "url")
            ));
            Ok(true)
        }
        Command::TaskUpdate {
            id,
            name,
            description,
            status,
            priority,
            assign,
            unassign,
            due,
        } => {
            let client = ctx.client()?;
            let mut body = Map::new();
            if let Some(name) = name {
                body.insert("name".into(), json!(name));
            }
            if let Some(text) = read_content(description)? {
                body.insert("markdown_content".into(), json!(text));
            }
            if let Some(status) = status {
                body.insert("status".into(), json!(status));
            }
            if let Some(priority) = priority {
                body.insert("priority".into(), json!(priority_number(&priority)?));
            }
            if !assign.is_empty() || !unassign.is_empty() {
                body.insert(
                    "assignees".into(),
                    json!({"add": user_ids(&client, &assign)?, "rem": user_ids(&client, &unassign)?}),
                );
            }
            if let Some(due) = due {
                body.insert("due_date".into(), json!(date_to_ms(&due)?));
            }
            if body.is_empty() {
                return Err("Nothing to update. Pass at least one option.".into());
            }
            let query = client.task_query(&id)?;
            let task = client.put(&format!("/v2/task/{id}"), &query, &Value::Object(body))?;
            if ctx.raw(&task) {
                return Ok(true);
            }
            out.info(&format!("Task <comment>{id}</comment> updated."));
            Ok(true)
        }
        Command::TaskDelete { id } => {
            if !ctx.prompt.confirm(&format!("Delete task {id}?"), false) {
                out.warn("Cancelled. Pass -n to delete without asking.");
                return Ok(false);
            }
            let client = ctx.client()?;
            client.delete(&format!("/v2/task/{id}"), &client.task_query(&id)?)?;
            out.info(&format!("Task <comment>{id}</comment> deleted."));
            Ok(true)
        }
        Command::Comments { task } => {
            let client = ctx.client()?;
            let comments = client.get(
                &format!("/v2/task/{task}/comment"),
                &client.task_query(&task)?,
            )?;
            if ctx.raw(&comments) {
                return Ok(true);
            }
            print_comments(out, &comments);
            Ok(true)
        }
        Command::Comment { task, body, notify } => {
            let text = body.read()?;
            let client = ctx.client()?;
            let mut body = comment_body(ctx, &client, &text)?;
            body.insert("notify_all".into(), json!(notify));
            let comment = client.post(
                &format!("/v2/task/{task}/comment"),
                &client.task_query(&task)?,
                &Value::Object(body),
            )?;
            if ctx.raw(&comment) {
                return Ok(true);
            }
            out.info(&format!("Comment added to <comment>{task}</comment>."));
            Ok(true)
        }
        Command::CommentEdit { id, body } => {
            let text = body.read()?;
            let client = ctx.client()?;
            // Only the text, so the assignee and resolved state are not overwritten.
            let body = comment_body(ctx, &client, &text)?;
            let comment = client.put(&format!("/v2/comment/{id}"), &[], &Value::Object(body))?;
            if ctx.raw(&comment) {
                return Ok(true);
            }
            out.info(&format!("Comment <comment>{id}</comment> updated."));
            Ok(true)
        }
        Command::Docs {
            parent_id,
            parent_type,
            cursor,
            limit,
        } => {
            let client = ctx.client()?;
            let mut query: Vec<(&str, String)> = Vec::new();
            if let (Some(id), Some(kind)) = (parent_id, parent_type) {
                query.push(("parent_id", id));
                query.push(("parent_type", parent_kind(&kind)?));
            }
            if let Some(cursor) = cursor {
                query.push(("cursor", cursor));
            }
            if let Some(limit) = limit {
                query.push(("limit", limit.to_string()));
            }
            let docs = client.get(
                &format!("/v3/workspaces/{}/docs", client.workspace()?),
                &query,
            )?;
            if ctx.raw(&docs) {
                return Ok(true);
            }
            let rows: Vec<Vec<String>> = items(&docs, "docs")
                .iter()
                .map(|d| {
                    vec![
                        s(d, "id"),
                        s(d, "name"),
                        parent_label(&d["parent"]),
                        ms_to_date(d.get("date_updated").or(d.get("date_created"))),
                    ]
                })
                .collect();
            if rows.is_empty() {
                out.warn("No Docs found.");
            } else {
                out.table(&["ID", "Name", "Parent", "Updated"], &rows);
            }
            if let Some(next) = docs
                .get("next_cursor")
                .and_then(Value::as_str)
                .filter(|c| !c.is_empty())
            {
                out.line(&format!("  <fg=gray>More Docs: --cursor {next}</>"));
            }
            Ok(true)
        }
        Command::Doc { id } => {
            let client = ctx.client()?;
            let base = format!("/v3/workspaces/{}/docs/{id}", client.workspace()?);
            let doc = client.get(&base, &[])?;
            let pages = client.get(&format!("{base}/page_listing"), &[])?;
            if ctx.json {
                ctx.raw(&json!({"doc": doc, "pages": pages}));
                return Ok(true);
            }
            out.table(
                &["Field", "Value"],
                &[
                    row(&["ID", &s(&doc, "id")]),
                    row(&["Name", &s(&doc, "name")]),
                    row(&["Parent", &parent_label(&doc["parent"])]),
                    row(&["Created", &ms_to_date(doc.get("date_created"))]),
                    row(&["Updated", &ms_to_date(doc.get("date_updated"))]),
                ],
            );
            let list = match &pages {
                Value::Array(list) => list.clone(),
                other => items(other, "pages").to_vec(),
            };
            if list.is_empty() {
                out.warn("This Doc has no pages.");
            } else {
                out.line("\n  <fg=green>Pages</>");
                print_pages(out, &list, 1);
            }
            Ok(true)
        }
        Command::DocCreate {
            name,
            parent_type,
            parent_id,
            visibility,
            page_name,
            body,
        } => {
            let client = ctx.client()?;
            let content = read_content(body)?;
            let mut payload = Map::new();
            payload.insert("name".into(), json!(name));
            payload.insert("create_page".into(), json!(content.is_none()));
            if let (Some(kind), Some(id)) = (parent_type, parent_id) {
                payload.insert(
                    "parent".into(),
                    json!({"id": id, "type": parent_kind(&kind)?}),
                );
            }
            if let Some(visibility) = visibility {
                payload.insert("visibility".into(), json!(visibility.to_uppercase()));
            }
            let base = format!("/v3/workspaces/{}/docs", client.workspace()?);
            let doc = client.post(&base, &[], &Value::Object(payload))?;
            let doc_id = s(&doc, "id");
            let page = match content {
                Some(content) => Some(client.post(
                    &format!("{base}/{doc_id}/pages"),
                    &[],
                    &json!({
                        "name": page_name.unwrap_or(name),
                        "content": content,
                        "content_format": "text/md",
                    }),
                )?),
                None => None,
            };
            if ctx.json {
                ctx.raw(&json!({"doc": doc, "page": page}));
                return Ok(true);
            }
            out.info(&format!("Doc <comment>{doc_id}</comment> created."));
            if let Some(page) = page {
                out.line(&format!("  Page: {}", s(&page, "id")));
            }
            Ok(true)
        }
        Command::Page { doc, page } => {
            let client = ctx.client()?;
            let page = client.get(
                &format!(
                    "/v3/workspaces/{}/docs/{doc}/pages/{page}",
                    client.workspace()?
                ),
                &[("content_format", "text/md".into())],
            )?;
            if ctx.raw(&page) {
                return Ok(true);
            }
            // Plain markdown on stdout, so it can be piped or saved.
            println!("{}", page["content"].as_str().unwrap_or_default());
            Ok(true)
        }
        Command::PageCreate {
            doc,
            name,
            sub_title,
            parent_page,
            body,
        } => {
            let client = ctx.client()?;
            let mut payload = Map::new();
            payload.insert("name".into(), json!(name));
            payload.insert("content_format".into(), json!("text/md"));
            payload.insert(
                "content".into(),
                json!(read_content(body)?.unwrap_or_default()),
            );
            if let Some(sub_title) = sub_title {
                payload.insert("sub_title".into(), json!(sub_title));
            }
            if let Some(parent) = parent_page {
                payload.insert("parent_page_id".into(), json!(parent));
            }
            let page = client.post(
                &format!("/v3/workspaces/{}/docs/{doc}/pages", client.workspace()?),
                &[],
                &Value::Object(payload),
            )?;
            if ctx.raw(&page) {
                return Ok(true);
            }
            out.info(&format!(
                "Page <comment>{}</comment> created.",
                s(&page, "id")
            ));
            Ok(true)
        }
        Command::PageEdit {
            doc,
            page,
            name,
            mode,
            body,
        } => {
            let mode = mode.to_lowercase();
            if !matches!(mode.as_str(), "replace" | "append" | "prepend") {
                return Err("Invalid --mode. Use replace, append or prepend.".into());
            }
            let mut payload = Map::new();
            if let Some(name) = name {
                payload.insert("name".into(), json!(name));
            }
            if let Some(content) = read_content(body)? {
                payload.insert("content".into(), json!(content));
                payload.insert("content_edit_mode".into(), json!(mode));
                payload.insert("content_format".into(), json!("text/md"));
            }
            if payload.is_empty() {
                return Err("Nothing to change. Pass --name or content.".into());
            }
            let client = ctx.client()?;
            let result = client.put(
                &format!(
                    "/v3/workspaces/{}/docs/{doc}/pages/{page}",
                    client.workspace()?
                ),
                &[],
                &Value::Object(payload),
            )?;
            if ctx.raw(&result) {
                return Ok(true);
            }
            out.info(&format!("Page <comment>{page}</comment> updated."));
            Ok(true)
        }
        Command::Open { task } => {
            let client = ctx.client()?;
            let found = client.get(&format!("/v2/task/{task}"), &client.task_query(&task)?)?;
            let url = s(&found, "url");
            out.info(&format!("Opening {url}"));
            open_browser(&url);
            Ok(true)
        }
        Command::SelfUpdate { check } => Ok(self_update(out, check)),
    }
}

// --- Commands with more logic ---------------------------------------------------

fn auth_save(ctx: &Ctx, token: Option<String>) -> Outcome {
    let out = ctx.out;
    let token = match token {
        Some(token) => token,
        None => ctx.prompt.password("ClickUp API token (pk_...)")?,
    };
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("Required.".into());
    }
    let client = Client::with_token(token.clone(), None);
    let (user, teams) = out.task("Checking the token", || -> Result<_, String> {
        Ok((client.get("/v2/user", &[])?, client.get("/v2/team", &[])?))
    })?;
    let teams = items(&teams, "teams");
    let options: Vec<(String, String)> = teams
        .iter()
        .map(|t| (s(t, "id"), format!("{} ({})", s(t, "name"), s(t, "id"))))
        .collect();
    let workspace = match (&ctx.workspace, options.len()) {
        (Some(id), _) => Some(id.clone()),
        (None, 0) => None,
        (None, 1) => Some(options[0].0.clone()),
        (None, _) => Some(ctx.prompt.select("Default workspace", &options, None)?),
    };
    Credentials {
        token,
        workspace: workspace.clone(),
    }
    .save()
    .map_err(|e| format!("Could not save {}: {e}", clickup::config_path().display()))?;
    out.info(&format!(
        "Saved. Logged in as <comment>{}</comment>, workspace <comment>{}</comment>.",
        s(&user["user"], "username"),
        workspace.as_deref().unwrap_or("-")
    ));
    Ok(true)
}

fn show_task(out: &Out, task: &Value) {
    let tags: Vec<String> = items(task, "tags").iter().map(|t| s(t, "name")).collect();
    let mut rows = vec![
        row(&["ID", &s(task, "id")]),
        row(&["Custom ID", &s(task, "custom_id")]),
        row(&["Name", &s(task, "name")]),
        row(&["Status", &s(&task["status"], "status")]),
        row(&["List", &s(&task["list"], "name")]),
        row(&["Assignees", &usernames(task)]),
        row(&["Priority", &s(&task["priority"], "priority")]),
        row(&["Due", &ms_to_date(task.get("due_date"))]),
        row(&["Created", &ms_to_date(task.get("date_created"))]),
        row(&["Updated", &ms_to_date(task.get("date_updated"))]),
    ];
    if !tags.is_empty() {
        rows.push(row(&["Tags", &tags.join(", ")]));
    }
    if let Some(parent) = task["parent"].as_str() {
        rows.push(row(&["Parent", parent]));
    }
    rows.push(row(&["URL", &s(task, "url")]));
    out.table(&["Field", "Value"], &rows);

    let description = task["markdown_description"]
        .as_str()
        .or(task["text_content"].as_str())
        .unwrap_or_default()
        .trim();
    if !description.is_empty() {
        out.line("\n  <fg=green>Description</>\n");
        println!("{description}");
    }
    let subtasks = items(task, "subtasks");
    if !subtasks.is_empty() {
        out.line("\n  <fg=green>Subtasks</>");
        let rows: Vec<Vec<String>> = subtasks.iter().map(task_row).collect();
        out.table(
            &["ID", "Name", "Status", "Assignees", "Priority", "Due"],
            &rows,
        );
    }
}

/// `comment_text` for plain text, or the `comment` array when it mentions a
/// workspace member.
fn comment_body(ctx: &Ctx, client: &Client, text: &str) -> Result<Map<String, Value>, String> {
    let mut body = Map::new();
    if mention::has_candidates(text) {
        let teams = client.get("/v2/team", &[])?;
        let users: Vec<&Value> = items(&teams, "teams")
            .iter()
            .filter(|t| client.workspace.as_ref().is_none_or(|w| s(t, "id") == *w))
            .flat_map(|t| items(t, "members"))
            .map(|m| &m["user"])
            .collect();
        let resolved = mention::resolve(text, &users)?;
        for name in resolved.unknown {
            let warning = format!("No member matches \"@{name}\", sent as plain text.");
            if ctx.json {
                eprintln!("{warning}");
            } else {
                ctx.out.warn(&warning);
            }
        }
        if let Some(segments) = resolved.segments {
            body.insert("comment".into(), Value::Array(segments));
            return Ok(body);
        }
    }
    body.insert("comment_text".into(), json!(text));
    Ok(body)
}

fn print_comments(out: &Out, comments: &Value) {
    let comments = items(comments, "comments");
    if comments.is_empty() {
        out.warn("No comments.");
        return;
    }
    out.line("\n  <fg=green>Comments</> <fg=gray>(newest first)</>");
    for comment in comments {
        out.line(&format!(
            "\n  <fg=white;options=bold>{}</> <fg=gray>{} #{}</>",
            s(&comment["user"], "username"),
            ms_to_date(comment.get("date")),
            s(comment, "id")
        ));
        for line in comment["comment_text"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .lines()
        {
            println!("  {line}");
        }
    }
}

fn print_pages(out: &Out, pages: &[Value], depth: usize) {
    for page in pages {
        out.line(&format!(
            "{}- {} <fg=gray>{}</>",
            "  ".repeat(depth),
            s(page, "name"),
            s(page, "id")
        ));
        print_pages(out, items(page, "pages"), depth + 1);
    }
}

// --- Helpers ----------------------------------------------------------------

/// The markdown from `--content`/`--file` ("-" reads stdin); None when
/// neither was given.
fn read_content(content: Content) -> Result<Option<String>, String> {
    let stdin = || {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| format!("Could not read stdin: {e}"))?;
        Ok::<_, String>(text)
    };
    match (content.content, content.file) {
        (Some(_), Some(_)) => Err("Pass --content or --file, not both.".into()),
        (Some(text), None) if text == "-" => stdin().map(Some),
        (Some(text), None) => Ok(Some(text)),
        (None, Some(path)) if path.as_os_str() == "-" => stdin().map(Some),
        (None, Some(path)) => std::fs::read_to_string(&path)
            .map(Some)
            .map_err(|e| format!("Could not read {}: {e}", path.display())),
        (None, None) => Ok(None),
    }
}

fn me_id(client: &Client) -> Result<String, String> {
    Ok(s(&client.get("/v2/user", &[])?["user"], "id"))
}

/// User ids, with "me" resolved to the authenticated user.
fn user_ids(client: &Client, ids: &[String]) -> Result<Vec<i64>, String> {
    let mut me = None;
    ids.iter()
        .map(|id| {
            let id = if id.eq_ignore_ascii_case("me") {
                if me.is_none() {
                    me = Some(me_id(client)?);
                }
                me.clone().unwrap_or_default()
            } else {
                id.clone()
            };
            id.parse()
                .map_err(|_| format!("Invalid user id \"{id}\". Use a numeric id or \"me\"."))
        })
        .collect()
}

fn priority_number(priority: &str) -> Result<u8, String> {
    match priority.to_lowercase().as_str() {
        "urgent" | "1" => Ok(1),
        "high" | "2" => Ok(2),
        "normal" | "3" => Ok(3),
        "low" | "4" => Ok(4),
        _ => Err(format!(
            "Invalid priority \"{priority}\". Use urgent, high, normal or low."
        )),
    }
}

fn parent_kind(kind: &str) -> Result<String, String> {
    let kind = kind.to_uppercase();
    match kind.as_str() {
        "SPACE" | "FOLDER" | "LIST" | "TASK" | "EVERYTHING" | "WORKSPACE" => Ok(kind),
        _ => Err(format!(
            "Invalid parent type \"{kind}\". Use SPACE, FOLDER, LIST, TASK, EVERYTHING or WORKSPACE."
        )),
    }
}

/// Doc parent as `TYPE id`; v3 returns the type as a number.
fn parent_label(parent: &Value) -> String {
    let kind = match &parent["type"] {
        Value::Number(n) => match n.as_i64() {
            Some(4) => "SPACE".into(),
            Some(5) => "FOLDER".into(),
            Some(6) => "LIST".into(),
            Some(7) => "EVERYTHING".into(),
            Some(12) => "WORKSPACE".into(),
            Some(1) => "TASK".into(),
            _ => n.to_string(),
        },
        Value::String(t) => t.clone(),
        _ => return "-".into(),
    };
    format!("{kind} {}", s(parent, "id"))
}

fn task_row(task: &Value) -> Vec<String> {
    let id = task["custom_id"]
        .as_str()
        .map_or_else(|| s(task, "id"), str::to_string);
    vec![
        id,
        s(task, "name"),
        s(&task["status"], "status"),
        usernames(task),
        s(&task["priority"], "priority"),
        ms_to_date(task.get("due_date")),
    ]
}

fn usernames(task: &Value) -> String {
    let names: Vec<String> = items(task, "assignees")
        .iter()
        .map(|a| s(a, "username"))
        .collect();
    if names.is_empty() {
        "-".into()
    } else {
        names.join(", ")
    }
}

fn id_name_table(out: &Out, list: &[Value], empty: &str) {
    if list.is_empty() {
        out.warn(empty);
        return;
    }
    let rows: Vec<Vec<String>> = list
        .iter()
        .map(|x| vec![s(x, "id"), s(x, "name")])
        .collect();
    out.table(&["ID", "Name"], &rows);
}

/// An array field, empty when missing.
fn items<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// A field as text ("-" when missing or null).
fn s(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(v)) if !v.is_empty() => v.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => "-".into(),
    }
}

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|c| c.to_string()).collect()
}

fn mask(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() <= 8 {
        return "*".repeat(chars.len());
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{}{}{tail}", &token[..3], "*".repeat(chars.len() - 7))
}

fn open_browser(url: &str) {
    use std::process::Command as Process;
    let mut command = match std::env::var("BROWSER").ok().filter(|b| !b.is_empty()) {
        Some(browser) => {
            let mut c = Process::new(browser);
            c.arg(url);
            c
        }
        None if cfg!(windows) => {
            #[cfg_attr(not(windows), allow(unused_mut))]
            let mut c = Process::new("cmd");
            #[cfg(windows)]
            std::os::windows::process::CommandExt::raw_arg(
                &mut c,
                format!("/C start \"\" \"{url}\""),
            );
            c
        }
        None if cfg!(target_os = "macos") => {
            let mut c = Process::new("open");
            c.arg(url);
            c
        }
        None => {
            let mut c = Process::new("xdg-open");
            c.arg(url);
            c
        }
    };
    let _ = command.spawn();
}

fn self_update(out: &Out, check: bool) -> bool {
    let current = env!("CARGO_PKG_VERSION");
    out.info(&format!("Current version: <comment>{current}</comment>"));

    let releases = match self_update::backends::github::Update::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name("clickup")
        .current_version(current)
        .build()
        .and_then(|u| u.get_latest_release())
    {
        Ok(r) => r,
        Err(e) => {
            out.error(&format!("Failed to fetch latest release from GitHub: {e}"));
            return false;
        }
    };
    let Some(release) = releases.latest() else {
        out.error("Invalid release data from GitHub.");
        return false;
    };
    let latest = release.version().trim_start_matches('v').to_string();

    if !self_update::version::bump_is_greater(current, &latest).unwrap_or(false) {
        out.info("You are already using the latest version.");
        return true;
    }
    out.info(&format!(
        "A new version is available: <comment>{latest}</comment>"
    ));
    if check {
        return true;
    }

    let target = self_update::get_target();
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    let asset_name = format!("{REPO_NAME}-{latest}-{target}.{ext}");
    let Some(asset) = release.assets().iter().find(|a| a.name() == asset_name) else {
        out.error(&format!(
            "Release asset {asset_name} not found in the latest release."
        ));
        return false;
    };

    let result = (|| -> Result<(), String> {
        let tmp = std::env::temp_dir().join(format!("clickup_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let archive = tmp.join(&asset_name);
        out.task("Downloading update", || {
            let mut file = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
            self_update::Download::from_url(asset.download_url())
                .request_header("Accept", "application/octet-stream")
                .download_to(&mut file)
                .map_err(|e| format!("Failed to download the update: {e}"))
        })?;
        let bin = format!("clickup{}", std::env::consts::EXE_SUFFIX);
        let replaced = out.task("Replacing binary", || {
            self_update::Extract::from_source(&archive)
                .extract_file(&tmp, &bin)
                .map_err(|e| format!("Failed to extract the update: {e}"))?;
            self_replace::self_replace(tmp.join(&bin))
                .map_err(|e| format!("Failed to replace the binary: {e}"))
        });
        let _ = std::fs::remove_dir_all(&tmp);
        replaced
    })();

    if let Err(e) = result {
        out.error(&e);
        return false;
    }
    println!();
    out.info(&format!(
        "Successfully updated to <comment>{latest}</comment>."
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_priorities_and_parent_types() {
        assert_eq!(priority_number("High"), Ok(2));
        assert_eq!(priority_number("4"), Ok(4));
        assert!(priority_number("meh").is_err());
        assert_eq!(parent_kind("list"), Ok("LIST".into()));
        assert!(parent_kind("board").is_err());
        assert_eq!(parent_label(&json!({"id": "9", "type": 6})), "LIST 9");
        assert_eq!(parent_label(&Value::Null), "-");
    }

    #[test]
    fn masks_tokens_and_reads_fields() {
        assert_eq!(mask("pk_1234567890ABCD"), "pk_**********ABCD");
        assert_eq!(s(&json!({"a": 5}), "a"), "5");
        assert_eq!(s(&json!({"a": null}), "a"), "-");
    }
}
