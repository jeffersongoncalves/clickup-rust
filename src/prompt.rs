//! Laravel Prompts stand-ins: line-based questions on stdin. Without
//! interaction (`-n`, or stdin closed) they return the default, and a
//! required answer with no default fails with "Required." like Prompts.

use std::io::{BufRead, IsTerminal, Write};

pub struct Prompt {
    pub interactive: bool,
}

const REQUIRED: &str = "Required.";

/// One line from stdin after `  label: `; None at EOF.
fn ask(label: &str) -> Option<String> {
    print!("  {label}: ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).ok()? == 0 {
        return None;
    }
    Some(line.trim_end_matches(['\r', '\n']).to_string())
}

impl Prompt {
    fn answer(
        &self,
        label: &str,
        required: bool,
        secret: bool,
        validate: impl Fn(&str) -> Option<&'static str>,
    ) -> Result<String, String> {
        if self.interactive {
            loop {
                let answer = if secret && std::io::stdin().is_terminal() {
                    rpassword::prompt_password(format!("  {label}: ")).ok()
                } else {
                    ask(label)
                };
                let Some(answer) = answer else { break };
                if answer.is_empty() && required {
                    println!("  {REQUIRED}");
                    continue;
                }
                if let Some(error) = validate(&answer) {
                    println!("  {error}");
                    continue;
                }
                return Ok(answer);
            }
        }
        if required {
            Err(REQUIRED.into())
        } else {
            Ok(String::new())
        }
    }

    pub fn password(&self, label: &str) -> Result<String, String> {
        self.answer(label, true, true, |_| None)
    }

    /// Pick one of `(value, label)` options by number, value or label; the
    /// value is returned. Empty answer or no interaction: the default, else
    /// the first option.
    pub fn select(
        &self,
        label: &str,
        options: &[(String, String)],
        default: Option<&str>,
    ) -> Result<String, String> {
        let fallback = default
            .map(str::to_string)
            .or_else(|| options.first().map(|(v, _)| v.clone()))
            .ok_or(REQUIRED)?;
        if !self.interactive {
            return Ok(fallback);
        }
        println!("  {label}");
        for (i, (_, text)) in options.iter().enumerate() {
            println!("  [{}] {text}", i + 1);
        }
        loop {
            let Some(answer) = ask("Choice") else {
                return Ok(fallback);
            };
            let answer = answer.trim();
            if answer.is_empty() {
                return Ok(fallback);
            }
            let by_number = answer
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| options.get(i));
            if let Some((value, _)) =
                by_number.or_else(|| options.iter().find(|(v, t)| v == answer || t == answer))
            {
                return Ok(value.clone());
            }
            println!("  Invalid choice.");
        }
    }

    pub fn confirm(&self, label: &str, default: bool) -> bool {
        if !self.interactive {
            return default;
        }
        let hint = if default { "yes" } else { "no" };
        loop {
            let Some(answer) = ask(&format!("{label} (yes/no) [{hint}]")) else {
                return default;
            };
            match answer.trim().to_lowercase().as_str() {
                "" => return default,
                "y" | "yes" => return true,
                "n" | "no" => return false,
                _ => println!("  Please answer yes or no."),
            }
        }
    }
}
