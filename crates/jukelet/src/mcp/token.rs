//! The token `jukelet mcp` calls the node with, read from a file its configuration names (ADR 0023: the stdio bridge
//! "uses a token from its configuration").
//!
//! The file holds the secret that `token.make` answered, alone, as a line. It is named on the command line, which an
//! assistant's configuration of its MCP servers holds and which other users of the machine can see in the list of
//! processes; the secret itself is never written there. The file is to be its owner's alone, as a key of SSH is: one
//! that others may read or write is refused, on systems that say who may. Nothing this module says of a file it
//! refuses quotes what is in it.

use jukelet_api::token::SECRET_PREFIX;
use std::fmt;
use std::io::Read;
use std::path::Path;

/// The longest file of a token that is read, in bytes: a secret is a few dozen characters.
const FILE_AT_MOST: u64 = 4096;

/// The secret of a token, which is shown nowhere: not in a log, an error or a failed assertion.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// The secret, for the one place that sends it: the header of a request to the node.
    pub fn bearer(&self) -> &str {
        &self.0
    }

    /// A secret as `token.make` answers it: the prefix of every token's secret and at least one letter or digit
    /// after it, nothing else. What could end the request's header, as a line end, is therefore never sent.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let secret = text.trim();
        let rest = (secret.strip_prefix(SECRET_PREFIX))
            .ok_or("it does not hold the secret of a token, which begins with `jukelet-`")?;
        if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(
                "what follows `jukelet-` in it is not the secret of a token, letters and digits on one line",
            );
        }
        Ok(Self(secret.to_owned()))
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// Reads the secret of a token from the file at `path`.
pub fn read(path: &Path) -> Result<Secret, String> {
    let shown = path.display();
    let file = std::fs::File::open(path)
        .map_err(|error| format!("the token's file {shown} cannot be read: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = (file.metadata())
            .map_err(|error| format!("the token's file {shown} cannot be read: {error}"))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(format!(
                "the token's file {shown} may be read or changed by others than its owner; make it the owner's \
                 alone, as with `chmod 600 {shown}`"
            ));
        }
    }
    let mut text = String::new();
    file.take(FILE_AT_MOST + 1)
        .read_to_string(&mut text)
        .map_err(|_| format!("the token's file {shown} is not text"))?;
    if text.len() as u64 > FILE_AT_MOST {
        return Err(format!(
            "the token's file {shown} is longer than {FILE_AT_MOST} bytes; it holds the secret alone"
        ));
    }
    Secret::parse(&text).map_err(|why| format!("the token's file {shown}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MADE_UP: &str =
        "jukelet-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_secret_is_read_as_a_line_and_shown_nowhere() {
        let secret = Secret::parse(&format!("{MADE_UP}\n")).unwrap();
        assert_eq!(secret.bearer(), MADE_UP);
        assert_eq!(format!("{secret:?}"), "Secret(…)");
        for wrong in [
            "",
            "jukelet-",
            "0123456789abcdef",
            "jukelet-0123\r\nX-Other: 1",
            "jukelet-0123 4567",
            "Bearer jukelet-0123",
        ] {
            let why = Secret::parse(wrong).unwrap_err();
            assert!(!why.contains("0123"), "{why}");
        }
    }

    #[test]
    fn a_file_others_may_read_is_refused_and_its_content_is_not_said() {
        let folder = std::env::temp_dir().join(format!("jukelet-mcp-token-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("token");
        std::fs::write(&path, format!("{MADE_UP}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            let refused = read(&path).unwrap_err();
            assert!(refused.contains("chmod 600"), "{refused}");
            assert!(!refused.contains(MADE_UP), "{refused}");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert_eq!(read(&path).unwrap().bearer(), MADE_UP);
        std::fs::write(&path, "not-a-token\n").unwrap();
        let refused = read(&path).unwrap_err();
        assert!(!refused.contains("not-a-token"), "{refused}");
        let missing = read(&folder.join("none")).unwrap_err();
        assert!(missing.contains("cannot be read"), "{missing}");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
