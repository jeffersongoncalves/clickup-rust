//! Terminal output shaped like Laravel's console components (info/warn/error
//! lines, tasks) and Symfony's table, like the other jeffersongoncalves CLIs.
//! Colours only on a terminal, and never with NO_COLOR (`--ansi` /
//! `--no-ansi` force them on/off).

use std::io::IsTerminal;

pub struct Out {
    color: bool,
    width: usize,
}

const RESET: &str = "\x1b[0m";

impl Out {
    pub fn new(force_color: Option<bool>) -> Self {
        let color = match force_color {
            Some(forced) => {
                if forced {
                    enable_ansi();
                }
                forced
            }
            None => {
                std::io::stdout().is_terminal()
                    && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
                    && enable_ansi()
            }
        };
        let width = std::env::var("COLUMNS")
            .ok()
            .and_then(|c| c.parse().ok())
            .or_else(|| terminal_size::terminal_size().map(|(w, _)| w.0 as usize))
            .unwrap_or(80);
        Self { color, width }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}{RESET}")
        } else {
            s.to_string()
        }
    }

    /// Render Symfony console tags: `<comment>`, `<fg=color[;options=bold]>`
    /// and `</>`. Anything else that looks like a tag is left as is.
    pub fn markup(&self, s: &str) -> String {
        let mut result = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(start) = rest.find('<') {
            result.push_str(&rest[..start]);
            let after = &rest[start..];
            let Some(end) = after.find('>') else {
                result.push_str(after);
                return result;
            };
            match style_code(&after[1..end]) {
                Some(code) => {
                    if self.color {
                        result.push_str(&code);
                    }
                }
                None => result.push_str(&after[..=end]),
            }
            rest = &after[end + 1..];
        }
        result.push_str(rest);
        result
    }

    /// Text without its markup tags, for width calculations.
    fn plain(&self, s: &str) -> String {
        Out {
            color: false,
            width: self.width,
        }
        .markup(s)
    }

    /// `$this->line()`: a line with console markup.
    pub fn line(&self, s: &str) {
        println!("{}", self.markup(s));
    }

    fn component(&self, label: &str, code: &str, message: &str) {
        let mut message = message.to_string();
        if !message.ends_with(['.', '?', '!', ':']) {
            message.push('.');
        }
        // Laravel's `mx-2` margin: two spaces on both sides.
        println!(
            "\n  {} {}  \n",
            self.paint(code, &format!(" {label} ")),
            self.markup(&message)
        );
    }

    pub fn info(&self, message: &str) {
        self.component("INFO", "44;37", message);
    }

    pub fn warn(&self, message: &str) {
        self.component("WARN", "43;30", message);
    }

    pub fn error(&self, message: &str) {
        self.component("ERROR", "41;37", message);
    }

    /// Run a step, then print `  description ...... 12ms DONE` (or FAIL).
    pub fn task<T, E>(&self, description: &str, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let start = std::time::Instant::now();
        let result = f();
        let ms = start.elapsed().as_millis();
        let status = if result.is_ok() {
            self.paint("1;32", "DONE")
        } else {
            self.paint("1;31", "FAIL")
        };
        let time = format!("{ms}ms");
        let room = self.width.min(150).saturating_sub(4);
        let dots = room.saturating_sub(len(description) + time.len() + 4 + 3);
        println!(
            "  {description} {} {} {status}",
            self.paint("90", &".".repeat(dots.max(1))),
            self.paint("90", &time)
        );
        result
    }

    /// Symfony console table, default style. A cell with line breaks spans
    /// several lines of its row, and markup tags take no width, like Symfony.
    pub fn table(&self, headers: &[&str], rows: &[Vec<String>]) {
        let rows: Vec<Vec<String>> = rows
            .iter()
            .flat_map(|r| {
                let cells: Vec<Vec<&str>> = r.iter().map(|c| c.split('\n').collect()).collect();
                let height = cells.iter().map(Vec::len).max().unwrap_or(1);
                (0..height)
                    .map(|i| {
                        cells
                            .iter()
                            .map(|c| c.get(i).unwrap_or(&"").trim_end_matches('\r').to_string())
                            .collect()
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let widths: Vec<usize> = (0..headers.len())
            .map(|i| {
                rows.iter()
                    .map(|r| len(&self.plain(&r[i])))
                    .chain([len(headers[i])])
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let border = widths.iter().fold("+".to_string(), |acc, w| {
            format!("{acc}{}+", "-".repeat(w + 2))
        });
        let row = |cells: &[String], header: bool| {
            cells
                .iter()
                .zip(&widths)
                .fold("|".to_string(), |acc, (cell, w)| {
                    let pad = " ".repeat(w - len(&self.plain(cell)));
                    let padded = if header {
                        self.paint("32", &format!("{cell}{pad}"))
                    } else {
                        format!("{}{pad}", self.markup(cell))
                    };
                    format!("{acc} {padded} |")
                })
        };
        let headers: Vec<String> = headers.iter().map(|h| h.to_string()).collect();
        println!("{border}");
        println!("{}", row(&headers, true));
        println!("{border}");
        for r in &rows {
            println!("{}", row(r, false));
        }
        println!("{border}");
    }
}

/// ANSI code for a Symfony style tag body, None when it is not one.
fn style_code(tag: &str) -> Option<String> {
    match tag {
        "/" | "/comment" => return Some(RESET.into()),
        "comment" => return Some("\x1b[33m".into()),
        _ => {}
    }
    let mut codes = Vec::new();
    for part in tag.split(';') {
        let (key, value) = part.split_once('=')?;
        match key {
            "fg" => codes.push(color(value)?),
            "options" => {
                for option in value.split(',') {
                    codes.push(match option {
                        "bold" => "1",
                        "underscore" => "4",
                        _ => return None,
                    });
                }
            }
            _ => return None,
        }
    }
    (!codes.is_empty()).then(|| format!("\x1b[{}m", codes.join(";")))
}

fn color(name: &str) -> Option<&'static str> {
    Some(match name {
        "black" => "30",
        "red" => "31",
        "green" => "32",
        "yellow" => "33",
        "blue" => "34",
        "magenta" => "35",
        "cyan" => "36",
        "white" => "37",
        "gray" => "90",
        "default" => "39",
        _ => return None,
    })
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// Colours need virtual-terminal processing on the Windows console.
#[cfg(windows)]
fn enable_ansi() -> bool {
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE,
        SetConsoleMode,
    };
    // SAFETY: plain console API calls on this process's own stdout handle.
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        GetConsoleMode(handle, &mut mode) != 0
            && SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(not(windows))]
fn enable_ansi() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_strips_or_paints_symfony_tags() {
        let plain = Out {
            color: false,
            width: 80,
        };
        assert_eq!(
            plain.markup("<fg=white;options=bold>K-1</> <!-- m --> a<b"),
            "K-1 <!-- m --> a<b"
        );
        let colored = Out {
            color: true,
            width: 80,
        };
        assert_eq!(
            colored.markup("<fg=green>Yes</>"),
            "\x1b[32mYes\x1b[0m".to_string()
        );
        assert_eq!(
            colored.markup("<fg=white;options=bold>K</>"),
            "\x1b[37;1mK\x1b[0m"
        );
    }
}
