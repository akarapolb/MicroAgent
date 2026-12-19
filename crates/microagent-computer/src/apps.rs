//! Apps the computer never uses, and apps it only looks at.

/// Password managers and the system's own password prompts: never used, not even looked at, by
/// any host. Matched on the start of the app's name, letters and digits only, in lower case.
pub const PASSWORD_MANAGERS: &[&str] = &[
    "1password", "bitwarden", "keepass", "lastpass", "dashlane", "keeperpasswordmanager", "keeper", "enpass", "roboform", "nordpass", "protonpass", "pwsafe", "passwordsafe", "passbolt", "authy", "credentialuibroker", "credentialmanager", "credwiz",
];

/// The system's prompt for an administrator's yes: only its exact name.
const EXACT: &[&str] = &["consent"];

/// Browsers: the computer only looks at them. Their pages go through the browser's own rules.
pub const BROWSERS: &[&str] = &["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "iexplore", "arc", "chromium", "waterfox", "librewolf", "tor", "safari", "thorium", "yandex"];

/// Terminals and shells: the computer only looks at them, since a line typed there runs. Commands
/// go through the terminal's own tools and rules.
pub const TERMINALS: &[&str] = &[
    "cmd", "powershell", "powershellise", "pwsh", "windowsterminal", "wt", "conhost", "openconsole", "bash", "wsl", "wslhost", "mintty", "alacritty", "wezterm", "weztermgui", "putty", "kitty", "conemu", "conemu64", "cmder", "tabby", "hyper", "terminal", "iterm2", "gnometerminal", "konsole", "xterm", "git-bash", "gitbash", "sh", "zsh", "fish", "nu", "warp", "termius", "mobaxterm", "securecrt", "kittyputty",
];

/// Apps where Enter sends what was typed.
pub const MESSENGERS: &[&str] = &["teams", "msteams", "slack", "outlook", "olk", "hxoutlook", "thunderbird", "line", "whatsapp", "telegram", "discord", "signal", "skype", "zoom", "messenger", "wechat", "viber", "mattermost", "element", "zalo", "kakaotalk", "webex", "mail", "hxmail"];

/// Apps where Enter in a box or a page only starts a new line or moves to the next cell.
pub const ENTER_EDITS: &[&str] = &["excel", "winword", "powerpnt", "onenote", "notepad", "wordpad", "soffice", "scalc", "swriter", "simpress"];

/// An app's name as compared: letters and digits only, in lower case, without `.exe`.
pub fn plain(app: &str) -> String {
    let a = app.trim().to_lowercase();
    let a = a.strip_suffix(".exe").unwrap_or(&a);
    a.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether the app is a password manager or a password prompt of the system.
pub fn is_password_manager(app: &str, shown_name: &str) -> bool {
    let p = plain(app);
    !p.is_empty() && (PASSWORD_MANAGERS.iter().any(|m| p.starts_with(m)) || EXACT.contains(&p.as_str()))
        || shown_name.to_lowercase().contains("password manager")
}

pub fn is_terminal(app: &str) -> bool {
    let p = plain(app);
    TERMINALS.iter().any(|t| plain(t) == p)
}

pub fn is_messenger(app: &str) -> bool {
    let p = plain(app);
    !p.is_empty() && MESSENGERS.contains(&p.as_str())
}

pub fn enter_edits(app: &str) -> bool {
    ENTER_EDITS.contains(&plain(app).as_str())
}

pub fn is_browser(app: &str) -> bool {
    BROWSERS.contains(&plain(app).as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_managers_and_browsers() {
        for a in ["1Password.exe", "KeePassXC", "Bitwarden", "KeeperPasswordManager.exe", "CredentialUIBroker.exe", "consent.exe"] {
            assert!(is_password_manager(a, ""), "{a}");
        }
        assert!(is_password_manager("pm", "Acme Password Manager"));
        for a in ["excel", "winword", "explorer", "timekeeper", "consentform", ""] {
            assert!(!is_password_manager(a, ""), "{a}");
        }
        assert!(is_browser("msedge.exe") && is_browser("Chrome"));
        assert!(!is_browser("excel"));
    }
}
