# Privacy Policy

Last updated: January 1, 2027

This policy covers clickup-rust (the `clickup` command), a command-line tool for ClickUp published by Jefferson Gonçalves at <https://github.com/jeffersongoncalves/clickup-rust>.

**In short:** `clickup` runs on your computer and talks to ClickUp. It has no server of its own, no telemetry, no analytics and no ads. The developer does not receive your data.

## What is stored on your computer

| Data | Where |
|------|-------|
| Your ClickUp personal API token | The config file |
| The ID of your default workspace | The config file |

The config file is `%USERPROFILE%\.clickup\config.json` on Windows, `~/.clickup/config.json` on macOS and Linux.

**It is plain text, not encrypted.** On macOS and Linux its permissions let only your user read it. On Windows it has the permissions of your user folder. Anyone who can read it can use the saved login.

If you set the `CLICKUP_TOKEN` environment variable, commands use that token instead of the saved one.

## What is sent, and to whom

All connections use HTTPS, unless you configure a different address yourself.

- **ClickUp** (`api.clickup.com`): your API token, and the data each command reads or changes, such as workspaces, lists, tasks, comments and Docs.
- **GitHub**, only when you run `clickup self-update`: a request for the latest release, and its download.

As with any connection, each service also sees your IP address. ClickUp handles this data under the [ClickUp Privacy Policy](https://clickup.com/terms/privacy).

`clickup` opens your browser only when you ask it to open an item.

`clickup` does not send your data to the developer, and the developer does not sell or share it.

## How to delete your data

- **Token and workspace:** run `clickup auth:clear`, or delete the `.clickup` folder in your home folder.

Uninstalling `clickup` does not delete the config file. Deleting the saved token does not cancel it at ClickUp. To do that, regenerate it in ClickUp under **Settings > Apps > API Token**.

Data stays on your computer until you delete it.

## Changes and contact

Changes to this policy are published in this file, and its history is public in the repository. For privacy questions, write to the contact address in the [security policy](.github/SECURITY.md).
