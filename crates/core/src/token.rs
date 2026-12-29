use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;

/// Reads the token, creating the file with a new one if it is missing or empty.
/// Either way the file ends up readable by its owner only.
pub fn load_or_create_token(path: &Path) -> io::Result<String> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;

    let mut content = String::new();
    file.read_to_string(&mut content)?;
    let mut token = content.trim().to_string();
    if token.is_empty() {
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        token = bytes.iter().map(|b| format!("{b:02x}")).collect();
        file.write_all(token.as_bytes())?;
    }

    let allowed = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    if token.len() < 16 || !token.bytes().all(allowed) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "token must be 16+ characters: letters, digits, _ or -",
        ));
    }
    Ok(token)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn creates_keeps_and_validates_the_token() {
        let path = std::env::temp_dir().join(format!("cliplilt-token-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;

        let created = load_or_create_token(&path).unwrap();
        assert_eq!(created.len(), 48);
        assert_eq!(mode(), 0o600);
        assert_eq!(load_or_create_token(&path).unwrap(), created);

        // A token written by the Python prototype, with loose permissions.
        fs::write(&path, "abcDEF_123-abcDEF_123\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            load_or_create_token(&path).unwrap(),
            "abcDEF_123-abcDEF_123"
        );
        assert_eq!(mode(), 0o600);

        for bad in ["short", "has/slash/has/slash/has"] {
            fs::write(&path, bad).unwrap();
            assert!(load_or_create_token(&path).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }

        fs::write(&path, "").unwrap();
        assert_ne!(load_or_create_token(&path).unwrap(), created);
        fs::remove_file(&path).unwrap();
    }
}
