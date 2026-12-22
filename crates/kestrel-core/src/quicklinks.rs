use std::{fmt, net::Ipv6Addr, path::Path};

const QUERY: &str = "{query}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DestinationKind {
    Url,
    FilePath,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuicklinkDestination<'a> {
    kind: DestinationKind,
    prefix: &'a str,
    suffix: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationError {
    InvalidDestination,
    RepeatedQuery,
}

impl fmt::Display for DestinationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDestination => "enter an absolute file path or a URL with a scheme",
            Self::RepeatedQuery => "use at most one {query} placeholder",
        })
    }
}

impl std::error::Error for DestinationError {}

impl<'a> QuicklinkDestination<'a> {
    /// # Errors
    /// Rejects invalid destinations and templates with multiple arguments.
    pub fn parse(text: &'a str) -> Result<Self, DestinationError> {
        let mut parts = text.split(QUERY);
        let prefix = parts.next().unwrap_or_default();
        let suffix = parts.next();
        if parts.next().is_some() {
            return Err(DestinationError::RepeatedQuery);
        }
        let kind = if Path::new(text).is_absolute() && !text.contains('\0') {
            DestinationKind::FilePath
        } else if valid_url(text) {
            DestinationKind::Url
        } else {
            return Err(DestinationError::InvalidDestination);
        };
        Ok(Self {
            kind,
            prefix,
            suffix,
        })
    }

    #[must_use]
    pub const fn has_query(&self) -> bool {
        self.suffix.is_some()
    }

    #[must_use]
    pub fn substitute(&self, argument: &str) -> String {
        let mut result = self.prefix.to_owned();
        if let Some(suffix) = self.suffix {
            match self.kind {
                DestinationKind::FilePath => result.push_str(argument),
                DestinationKind::Url => {
                    const HEX: &[u8; 16] = b"0123456789ABCDEF";
                    for byte in argument.bytes() {
                        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                            result.push(char::from(byte));
                        } else {
                            result.push('%');
                            result.push(char::from(HEX[usize::from(byte >> 4)]));
                            result.push(char::from(HEX[usize::from(byte & 15)]));
                        }
                    }
                }
            }
            result.push_str(suffix);
        }
        result
    }
}

fn valid_url(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    if !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
    {
        return false;
    }
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let path = if let Some(rest) = rest.strip_prefix("//") {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if !valid_authority(&rest[..end], web) {
            return false;
        }
        &rest[end..]
    } else if web {
        return false;
    } else {
        rest
    };
    let (path, fragment) = path.split_once('#').unwrap_or((path, ""));
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    component(path, b"/:@") && component(query, b"/:@?") && component(fragment, b"/:@?")
}

fn valid_authority(authority: &str, host_required: bool) -> bool {
    let (user, host_port) = authority.rsplit_once('@').unwrap_or(("", authority));
    if !component(user, b":") {
        return false;
    }
    let port = if let Some(literal) = host_port.strip_prefix('[') {
        let Some((ip, tail)) = literal.split_once(']') else {
            return false;
        };
        if ip.parse::<Ipv6Addr>().is_err() {
            return false;
        }
        if tail.is_empty() {
            return true;
        }
        tail.strip_prefix(':')
    } else {
        let (host, port) = host_port.split_once(':').unwrap_or((host_port, ""));
        if (host_required && host.is_empty()) || !component(host, b"") {
            return false;
        }
        Some(port)
    };
    port.is_some_and(|p| {
        p.is_empty() || (p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok())
    })
}

// A template token stands for unreserved data; existing percent escapes belong to the URL.
fn component(text: &str, extra: &[u8]) -> bool {
    text.split(QUERY).all(|literal| {
        let mut bytes = literal.bytes();
        while let Some(b) = bytes.next() {
            if b == b'%' {
                if !(0..2).all(|_| bytes.next().is_some_and(|digit| digit.is_ascii_hexdigit())) {
                    return false;
                }
            } else if b.is_ascii()
                && !(b.is_ascii_alphanumeric()
                    || b"-._~!$&'()*+,;=".contains(&b)
                    || extra.contains(&b))
            {
                return false;
            }
        }
        !literal.contains(|c: char| c.is_whitespace() || c.is_control())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_argument_is_literal_in_paths_and_encoded_in_urls() {
        for (template, expected) in [
            (
                "/links/https://archive/{query}.txt",
                "/links/https://archive/cà phê/&%~.txt",
            ),
            (
                "https://example.org/?q={query}#top",
                "https://example.org/?q=c%C3%A0%20ph%C3%AA%2F%26%25~#top",
            ),
            (
                "notes+v1:find/{query}",
                "notes+v1:find/c%C3%A0%20ph%C3%AA%2F%26%25~",
            ),
        ] {
            let destination = QuicklinkDestination::parse(template).unwrap();
            assert!(destination.has_query());
            assert_eq!(destination.substitute("cà phê/&%~"), expected);
        }
    }

    #[test]
    fn destinations_without_an_argument_keep_their_original_spelling() {
        let text = "HTTPS://[::1]:8443/caf%C3%A9";
        let destination = QuicklinkDestination::parse(text).unwrap();
        assert!(!destination.has_query());
        assert_eq!(destination.substitute("ignored"), text);
    }

    #[test]
    fn invalid_destinations_and_repeated_placeholders_are_rejected() {
        for text in [
            "relative/path",
            "1bad:query",
            "a/b://host",
            "https://",
            "https://host:bad",
            "https://[oops]",
            "x:a b",
            "x:%xy",
            "/a\0b",
        ] {
            assert_eq!(
                QuicklinkDestination::parse(text),
                Err(DestinationError::InvalidDestination),
                "{text:?}"
            );
        }
        for text in ["/{query}{query}", "https://e/{query}?q={query}"] {
            assert_eq!(
                QuicklinkDestination::parse(text),
                Err(DestinationError::RepeatedQuery)
            );
        }
    }
}
