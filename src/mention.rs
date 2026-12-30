//! `@mentions` in comments. ClickUp only notifies people through `tag`
//! segments carrying a user id, `@name` inside `comment_text` is plain text.

use serde_json::{Value, json};
use std::ops::Range;

/// A possible mention: where it sits in the text (with the `@`) and who it names.
struct Candidate<'a> {
    range: Range<usize>,
    name: &'a str,
}

/// Finds `@username`, `@user@example.com` and `@[Full Name]`. An `@` inside a
/// word, an email address or a URL path is not a mention.
fn candidates(text: &str) -> Vec<Candidate<'_>> {
    let mut found = Vec::new();
    let mut pos = 0;
    while let Some(at) = text[pos..].find('@').map(|i| pos + i) {
        let start = at + 1;
        pos = start;
        let before = text[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || "._-+/@".contains(c)) {
            continue;
        }
        let rest = &text[start..];
        let (name, end) = if let Some(inner) = rest.strip_prefix('[') {
            match inner.find([']', '\n']) {
                Some(len) if inner[len..].starts_with(']') => (&inner[..len], start + len + 2),
                _ => continue,
            }
        } else {
            let len = rest
                .find(|c: char| !(c.is_alphanumeric() || "._-+@".contains(c)))
                .unwrap_or(rest.len());
            // Punctuation closing a sentence is not part of the name.
            let name = rest[..len].trim_end_matches(['.', '_', '-', '+', '@']);
            (name, start + name.len())
        };
        if !name.trim().is_empty() {
            found.push(Candidate {
                range: at..end,
                name: name.trim(),
            });
            pos = end;
        }
    }
    found
}

/// Whether the text may mention someone, so the members are worth fetching.
pub fn has_candidates(text: &str) -> bool {
    !candidates(text).is_empty()
}

/// The text split for the API, and the names that match no member.
#[derive(Debug, PartialEq)]
pub struct Resolved {
    /// The `comment` array, None when nobody is mentioned.
    pub segments: Option<Vec<Value>>,
    pub unknown: Vec<String>,
}

/// Matches each mention against the full username or email of `users`, ignoring
/// case. Unknown names stay as text, an ambiguous one is an error.
pub fn resolve(text: &str, users: &[&Value]) -> Result<Resolved, String> {
    let mut segments = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    let mut sent = 0;
    for Candidate { range, name } in candidates(text) {
        let wanted = name.to_lowercase();
        let mut matches: Vec<&Value> = Vec::new();
        for user in users {
            let is = |key: &str| {
                user[key]
                    .as_str()
                    .is_some_and(|v| v.trim().to_lowercase() == wanted)
            };
            // The same person can show up in more than one workspace.
            if (is("username") || is("email")) && !matches.iter().any(|m| m["id"] == user["id"]) {
                matches.push(user);
            }
        }
        match matches[..] {
            [] => {
                if !unknown.iter().any(|u| u == name) {
                    unknown.push(name.to_string());
                }
            }
            [user] => {
                if range.start > sent {
                    segments.push(json!({"text": text[sent..range.start]}));
                }
                segments.push(json!({"type": "tag", "user": {"id": user["id"]}}));
                sent = range.end;
            }
            _ => {
                let emails: Vec<&str> =
                    matches.iter().filter_map(|u| u["email"].as_str()).collect();
                return Err(format!(
                    "\"@{name}\" matches more than one member. Use the email: {}.",
                    emails.join(", ")
                ));
            }
        }
    }
    if segments.is_empty() {
        return Ok(Resolved {
            segments: None,
            unknown,
        });
    }
    if sent < text.len() {
        segments.push(json!({"text": text[sent..]}));
    }
    Ok(Resolved {
        segments: Some(segments),
        unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<&str> {
        candidates(text).iter().map(|c| c.name).collect()
    }

    #[test]
    fn finds_mentions() {
        assert_eq!(
            names("@ana, @João. (@bob@example.com) @[Ana Silva]!"),
            ["ana", "João", "bob@example.com", "Ana Silva"]
        );
        for text in [
            "mail ana@example.com",
            "https://example.com/@ana",
            "a @ b",
            "@[open",
            "@[a\nb]",
            "@[ ]",
            "@",
        ] {
            assert!(names(text).is_empty(), "{text}: {:?}", names(text));
        }
    }

    #[test]
    fn resolves_members() {
        let ana = json!({"id": 7, "username": "Ana Silva", "email": "ana@example.com"});
        let twin = json!({"id": 8, "username": "Ana Silva", "email": "ana2@example.com"});
        let pending = json!({"id": 9, "username": null, "email": "new@example.com"});

        let done = resolve("Olá @[ana silva], e @nobody", &[&ana, &ana, &pending]).unwrap();
        assert_eq!(
            done.segments,
            Some(vec![
                json!({"text": "Olá "}),
                json!({"type": "tag", "user": {"id": 7}}),
                json!({"text": ", e @nobody"}),
            ])
        );
        assert_eq!(done.unknown, ["nobody"]);

        assert_eq!(resolve("@nobody", &[&ana]).unwrap().segments, None);
        assert_eq!(
            resolve("@NEW@example.com", &[&pending]).unwrap().segments,
            Some(vec![json!({"type": "tag", "user": {"id": 9}})])
        );

        let error = resolve("@[Ana Silva]", &[&ana, &twin]).unwrap_err();
        assert!(
            error.contains("ana@example.com, ana2@example.com"),
            "{error}"
        );
        assert!(resolve("@ana2@example.com", &[&ana, &twin]).is_ok());
    }
}
