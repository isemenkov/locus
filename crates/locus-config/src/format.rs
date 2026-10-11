//! The placeholder syntax of every bar text format: `{name}` stands for a
//! value, `{{` and `}}` for literal braces.

use std::fmt;

/// One piece of a parsed format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Placeholder(String),
}

/// Why a format does not parse or names a placeholder its widget lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// A `{` without its `}`, or a lone `}`; `at` is a byte offset.
    Unbalanced {
        at: usize,
    },
    /// `{}`, or a placeholder holding something other than `[a-z_]`.
    BadPlaceholder {
        at: usize,
    },
    Unknown {
        name: String,
    },
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unbalanced { at } => write!(f, "unbalanced brace at byte {at}"),
            Self::BadPlaceholder { at } => write!(f, "malformed placeholder at byte {at}"),
            Self::Unknown { name } => write!(f, "unknown placeholder {{{name}}}"),
        }
    }
}

/// # Errors
///
/// [`FormatError::Unbalanced`] or [`FormatError::BadPlaceholder`].
pub fn parse(template: &str) -> Result<Vec<Piece>, FormatError> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut chars = template.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '{' if chars.peek().map(|&(_, c)| c) == Some('{') => {
                chars.next();
                text.push('{');
            }
            '}' if chars.peek().map(|&(_, c)| c) == Some('}') => {
                chars.next();
                text.push('}');
            }
            '}' => return Err(FormatError::Unbalanced { at }),
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        None => return Err(FormatError::Unbalanced { at }),
                        Some((_, '}')) => break,
                        Some((_, c)) if c.is_ascii_lowercase() || c == '_' => name.push(c),
                        Some(_) => return Err(FormatError::BadPlaceholder { at }),
                    }
                }
                if name.is_empty() {
                    return Err(FormatError::BadPlaceholder { at });
                }
                if !text.is_empty() {
                    pieces.push(Piece::Text(std::mem::take(&mut text)));
                }
                pieces.push(Piece::Placeholder(name));
            }
            c => text.push(c),
        }
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    Ok(pieces)
}

/// Parses `template` and checks every placeholder is one of `allowed`.
///
/// # Errors
///
/// As [`parse`], or [`FormatError::Unknown`].
pub fn check(template: &str, allowed: &[&str]) -> Result<Vec<Piece>, FormatError> {
    let pieces = parse(template)?;
    for piece in &pieces {
        if let Piece::Placeholder(name) = piece
            && !allowed.contains(&name.as_str())
        {
            return Err(FormatError::Unknown { name: name.clone() });
        }
    }
    Ok(pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Piece {
        Piece::Text(s.to_owned())
    }

    fn ph(s: &str) -> Piece {
        Piece::Placeholder(s.to_owned())
    }

    #[test]
    fn placeholders_and_escapes() {
        assert_eq!(
            parse("{icon} {percent}%").unwrap(),
            [ph("icon"), text(" "), ph("percent"), text("%")]
        );
        assert_eq!(parse("{{x}} {a}").unwrap(), [text("{x} "), ph("a")]);
        assert_eq!(parse("").unwrap(), []);
        assert_eq!(parse("é{a}é").unwrap(), [text("é"), ph("a"), text("é")]);
    }

    #[test]
    fn malformed_formats() {
        assert_eq!(parse("a {b"), Err(FormatError::Unbalanced { at: 2 }));
        assert_eq!(parse("a } b"), Err(FormatError::Unbalanced { at: 2 }));
        assert_eq!(parse("{}"), Err(FormatError::BadPlaceholder { at: 0 }));
        assert_eq!(parse("{A}"), Err(FormatError::BadPlaceholder { at: 0 }));
        assert_eq!(
            check("{icon} {nope}", &["icon"]),
            Err(FormatError::Unknown {
                name: "nope".into()
            })
        );
    }
}
