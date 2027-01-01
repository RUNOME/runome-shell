//! Finds out whether the login rules of the computer want anything besides a password.

use std::{fs, path::PathBuf};

/// The rules that the password helper uses.
const SERVICE: &str = "polkit-1";
const FOLDERS: [&str; 3] = ["/etc/pam.d", "/usr/lib/pam.d", "/usr/etc/pam.d"];
/// Rules that refer to each other deeper than this refer to themselves.
const MAX_DEPTH: usize = 8;
const PASSWORD_RULE: &str = "pam_unix";
/// Rules that never ask for something, or only for the same password.
const QUIET_RULES: [&str; 20] = [
    "pam_cap",
    "pam_debug",
    "pam_deny",
    "pam_env",
    "pam_faildelay",
    "pam_faillock",
    "pam_gnome_keyring",
    "pam_group",
    "pam_keyinit",
    "pam_kwallet5",
    "pam_localuser",
    "pam_nologin",
    "pam_permit",
    "pam_rootok",
    "pam_securetty",
    "pam_shells",
    "pam_succeed_if",
    "pam_systemd_home",
    "pam_usertype",
    "pam_warn",
];

/// Returns the usual folders with login rules, the most important one first.
pub fn folders() -> Vec<PathBuf> {
    FOLDERS.map(PathBuf::from).to_vec()
}

/// Collects the names of all rules that check who somebody is, or nothing if a file is missing.
fn rules_of(service: &str, folders: &[PathBuf], depth: usize) -> Option<Vec<String>> {
    if depth > MAX_DEPTH {
        return None;
    }
    let text = folders
        .iter()
        .find_map(|folder| fs::read_to_string(folder.join(service)).ok())?
        .replace("\\\n", " ");
    let mut rules = Vec::new();
    for line in text.lines() {
        let line = line.split_once('#').map_or(line, |(rule, _)| rule);
        let mut words = line.split_whitespace();
        let Some(kind) = words.next() else {
            continue;
        };
        if kind == "@include" {
            rules.extend(rules_of(words.next()?, folders, depth + 1)?);
            continue;
        }
        if !kind.trim_start_matches('-').eq_ignore_ascii_case("auth") {
            continue;
        }
        let control = words.next()?;
        // A list of conditions in brackets can have spaces in it.
        if control.starts_with('[') && !control.ends_with(']') {
            words.find(|word| word.ends_with(']'))?;
        }
        let rule = words.next()?;
        if matches!(control, "include" | "substack") {
            rules.extend(rules_of(rule, folders, depth + 1)?);
        } else {
            let name = rule.rsplit('/').next().unwrap_or(rule);
            rules.push(name.trim_end_matches(".so").to_owned());
        }
    }
    Some(rules)
}

/// Returns whether a password is all that the rules ask for.
pub fn want_only_a_password(folders: &[PathBuf]) -> bool {
    let Some(rules) = rules_of(SERVICE, folders, 0) else {
        return false;
    };
    let is_known = |rule: &String| rule == PASSWORD_RULE || QUIET_RULES.contains(&rule.as_str());
    rules.iter().any(|rule| rule == PASSWORD_RULE) && rules.iter().all(is_known)
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    fn is_password_only(name: &str, files: &[(&str, &str)]) -> bool {
        let folder = env::temp_dir().join(format!("runome-login-rules-{name}-{}", process::id()));
        fs::create_dir_all(&folder).expect("the folder can be made");
        for (file, text) in files {
            fs::write(folder.join(file), text).expect("the file can be written");
        }
        let answer = want_only_a_password(&["/nonexistent".into(), folder.clone()]);
        fs::remove_dir_all(folder).expect("the folder is ours");
        answer
    }

    const ARCH: &str = "#%PAM-1.0
auth       required                    pam_faillock.so      preauth
-auth      [success=2 default=ignore]  pam_systemd_home.so
auth       [success=1 default=bad]     pam_unix.so          try_first_pass nullok
auth       [default=die]               pam_faillock.so      authfail
account    required                    pam_something.so";

    #[test]
    fn rules_of_other_files_count() {
        let include = ("polkit-1", "auth include system-auth\n");
        assert!(is_password_only("arch", &[include, ("system-auth", ARCH)]));
        assert!(!is_password_only("missing", &[include]));
        let debian = ("polkit-1", "@include common-auth\n");
        let common = (
            "common-auth",
            "auth\t[success=1 default=ignore]\t/lib/security/pam_unix.so\n",
        );
        assert!(is_password_only("debian", &[debian, common]));
    }

    #[test]
    fn other_ways_to_log_in_are_noticed() {
        let fingerprint = "auth sufficient pam_fprintd.so\nauth required pam_unix.so\n";
        assert!(!is_password_only("finger", &[("polkit-1", fingerprint)]));
        assert!(!is_password_only(
            "none",
            &[("polkit-1", "auth required pam_permit.so\n")]
        ));
        assert!(!is_password_only("loop", &[("polkit-1", "auth include polkit-1\n")]));
    }
}
