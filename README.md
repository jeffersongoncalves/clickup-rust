![clickup-rust](banners/clickup-rust.png)

# clickup-rust

[ClickUp](https://clickup.com) from the terminal: browse workspaces, spaces, folders and lists, read tasks with their markdown description, subtasks and comments, create and update tasks, comment, and write Docs and pages in markdown. One native `clickup` binary, no runtime to install.

```console
> clickup tasks --me --status "in progress"
+--------+-------------------+-------------+-----------+----------+------------+
| ID     | Name              | Status      | Assignees | Priority | Due        |
+--------+-------------------+-------------+-----------+----------+------------+
| DEV-7  | Fix login         | in progress | jeff      | high     | 2026-12-14 |
| DEV-12 | Add dark mode     | in progress | jeff      | normal   | -          |
+--------+-------------------+-------------+-----------+----------+------------+
```

## Install

**Scoop**

```console
scoop bucket add clickup-rust https://github.com/jeffersongoncalves/clickup-rust
scoop install clickup-rust
```

**Cargo**

```console
cargo install jeffersongoncalves-clickup-rust
```

**Release binaries**: download the archive for your platform from [Releases](https://github.com/jeffersongoncalves/clickup-rust/releases) (Windows, macOS and Linux, x64 and arm64) and put `clickup` on your `PATH`. `clickup self-update` keeps it current.

## Authentication

Create a personal API token in ClickUp (avatar > **Settings** > **Apps** > **API Token**, it starts with `pk_`), then:

```console
clickup auth:save
```

It checks the token and saves it with your default workspace (asked when the token sees more than one) to `~/.clickup/config.json`. `auth:show` prints it with the token masked; `auth:clear` removes it.

Environment variables win over the file, handy in CI or for agents:

| Variable | Meaning |
|---|---|
| `CLICKUP_TOKEN` | Personal API token |
| `CLICKUP_WORKSPACE` | Workspace (team) id |

`--workspace <id>` (`-w`) overrides both for one call.

## Usage

Task commands take the task id (`86b0x1y2z`) or its custom id (`DEV-123`). Text for descriptions and pages is markdown, for comments [plain text](#comments), from `--content "..."`, `--file notes.md`, or stdin with `--content -`.

### Hierarchy

```console
clickup me
clickup workspaces
clickup spaces
clickup folders <space-id>            # with their lists
clickup lists --folder <folder-id>
clickup lists --space <space-id>      # lists outside folders
clickup statuses <list-id>
clickup members <list-id>
```

### Tasks

```console
clickup tasks --list <list-id>
clickup tasks --me --status "in progress" --closed     # whole workspace
clickup tasks --space <space-id> --assignee 123 --tag bug --page 1

clickup task DEV-7                   # details, markdown description, subtasks
clickup task DEV-7 --comments

clickup task:create --list <list-id> --name "Add dark mode" --content - \
  --status "to do" --priority high --assignee me --tag ui --due 2026-12-31
clickup task:create --list <list-id> --name "Write tests" --parent DEV-7

clickup task:update DEV-7 --status done --assign 123 --unassign me
clickup task:update DEV-7 --file description.md
clickup task:delete DEV-7
```

Priorities: `urgent`, `high`, `normal`, `low` (or `1`-`4`). Dates: `YYYY-MM-DD`. `--assignee`/`--assign`/`--unassign` take a user id or `me`.

### Comments

```console
clickup comments DEV-7               # each one with its #id
clickup comment DEV-7 "Deployed to staging" --notify
clickup comment DEV-7 "@[Ana Silva] can you review? cc @bob@example.com"
clickup comment:edit <comment-id> "Deployed to production"
```

Mention workspace members with `@username`, `@email` or, for names with spaces, `@[Full Name]`. The full username or email must match (case is ignored). A name that matches nobody stays as text, with a warning; one that matches several members is an error, so use the email. ClickUp may not notify you when you mention yourself, and team (group) mentions are not supported.

Apart from mentions, comments are **plain text**: ClickUp does not render markdown in them, so `**bold**` or `# Title` shows up with the symbols. For formatted text, use the task description or a Doc. `comment:edit` replaces the whole text.

### Docs

```console
clickup docs
clickup docs --parent-type space --parent-id <space-id>
clickup doc <doc-id>                 # details and page tree

clickup doc:create --name "Release notes" --parent-type list --parent-id <list-id> --file notes.md
clickup page <doc-id> <page-id> > page.md
clickup page:create <doc-id> --name "1.1.0" --parent-page <page-id> --file changes.md
clickup page:edit <doc-id> <page-id> --mode append --content "- one more change"
```

`doc:create` with content creates the Doc and its first page in one go (named after the Doc, or `--page-name`). `page:edit --mode` is `replace` (default), `append` or `prepend`.

### Scripting

Every command takes `--json` to print the raw API response, and `-n` to never prompt (`task:delete -n` deletes without asking).

```console
clickup tasks --list 901 --json | jq -r '.tasks[].name'
```

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | Error (message printed), invalid usage, or a cancelled prompt |

## License

MIT. See [LICENSE.md](LICENSE.md).
