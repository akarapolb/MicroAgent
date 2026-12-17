//! Files that may hold secrets: passwords, keys, tokens. They ask even to be read.

/// Folders whose files all count as secret, wherever they are.
pub const SECRET_FOLDERS: &[&str] = &[".ssh", ".gnupg", ".aws", ".kube", ".azure", ".docker", ".password-store"];

/// Whole names that hold secrets.
const NAMES: &[&str] = &[
    ".env", ".netrc", "_netrc", ".pgpass", ".npmrc", ".pypirc", ".git-credentials", ".htpasswd", ".dockercfg", "credentials", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "known_hosts", "authorized_keys", "keychain", "login.keychain-db", "key3.db", "key4.db", "logins.json", "wallet.dat",
];

/// Endings of names that hold secrets.
const ENDINGS: &[&str] = &[".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".kdbx", ".ppk", ".gpg", ".secret", ".secrets", ".token", ".ovpn", ".mobileprovision"];

/// Starts of names that hold secrets, before a dot or a dash: `credentials.json`, `secrets.yaml`.
const STARTS: &[&str] = &["credentials", "secrets", "secret", "client_secret", "service-account", "service_account", ".env"];

/// Endings that mark a file as an example with no real secret in it: `.env.example`.
const EXAMPLES: &[&str] = &[".example", ".sample", ".template", ".dist", ".pub"];

/// Whether a file may hold secrets, by its path (as shown or on the computer): its name, or a
/// folder it is in, such as `.ssh`. Case does not count. An example file (`.env.example`) and a
/// public key (`id_rsa.pub`) do not.
pub fn holds_secrets(path: &str) -> bool {
    let p = path.replace('\\', "/").to_lowercase();
    let names: Vec<&str> = p.split('/').filter(|n| !n.is_empty()).collect();
    let Some(name) = names.last() else { return false };
    if names[..names.len() - 1].iter().any(|n| SECRET_FOLDERS.contains(n)) {
        return true;
    }
    if EXAMPLES.iter().any(|e| name.ends_with(e)) {
        return false;
    }
    NAMES.contains(name) || ENDINGS.iter().any(|e| name.ends_with(e)) || STARTS.iter().any(|s| name.strip_prefix(s).is_some_and(|rest| rest.starts_with('.') || rest.starts_with('-') || rest.starts_with('_')))
}

#[cfg(test)]
mod tests {
    use super::holds_secrets;

    #[test]
    fn secret_files_are_known_by_name() {
        for p in ["Docs/.env", "Docs/app/.env.local", "Docs/.ENV.production", "Site/server.key", "Docs/cert.PEM", "Docs/.ssh/config", "C:\\Users\\dana\\.aws\\config", "Docs/credentials.json", "Docs/secrets.yaml", "Docs/client_secret_123.json", "Docs/id_ed25519", "Docs/vault.kdbx", "Docs/.npmrc", "Docs/.git-credentials"] {
            assert!(holds_secrets(p), "{p}");
        }
        for p in ["Docs/.env.example", "Docs/id_rsa.pub", "Docs/plan.txt", "Docs/keys.txt", "Docs/environment.md", "Docs/secretary.doc", "Docs/monkey.png", "Docs/credentials-howto.md.sample"] {
            assert!(!holds_secrets(p), "{p}");
        }
    }
}
