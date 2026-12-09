use std::io;
use std::path::Path;

/// Configures secure file permissions for SSH configuration and backup files.
#[cfg(unix)]
pub fn set_secure_file_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let perms = std::fs::Permissions::from_mode(0o600);
    std::fs::set_permissions(path, perms)
}

/// Configures secure directory permissions (0700 on Unix).
#[cfg(unix)]
pub fn set_secure_dir_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let perms = std::fs::Permissions::from_mode(0o700);
    std::fs::set_permissions(path, perms)
}

/// Configures file permissions on Windows (ensures file is not read-only).
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
pub fn set_secure_file_permissions(path: &Path) -> io::Result<()> {
    let metadata = std::fs::metadata(path)?;
    let mut perms = metadata.permissions();
    if perms.readonly() {
        perms.set_readonly(false);
        std::fs::set_permissions(path, perms)?;
    }
    Ok(())
}

/// Configures directory permissions on Windows (no-op).
#[cfg(windows)]
pub fn set_secure_dir_permissions(_path: &Path) -> io::Result<()> {
    Ok(())
}
