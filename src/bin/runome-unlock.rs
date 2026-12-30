//! Checks the password of the user who runs it, for the lock screen.
//!
//! The password comes from standard input, messages for the user go to standard output,
//! and the exit code says whether the password was right.

use std::{
    ffi::{CStr, CString},
    io::{self, Read},
    path::Path,
    process::ExitCode,
};

use nix::unistd::{User, getuid};
use pam_client2::{Context, ConversationHandler, ErrorCode, Flag};
use zeroize::Zeroizing;

const WRONG_PASSWORD: u8 = 1;
const COULD_NOT_CHECK: u8 = 2;
const MAX_PASSWORD_BYTES: u64 = 4096;
/// The rules made for this program, which an installed copy brings along.
const OWN_SERVICE: &str = "runome-unlock";
/// Rules that exist on every computer where users can log in.
const COMMON_SERVICE: &str = "login";
const SERVICE_FOLDERS: [&str; 2] = ["/etc/pam.d", "/usr/lib/pam.d"];

/// Answers the first question for a password and refuses every other question.
struct Answers {
    password: Option<CString>,
}

impl ConversationHandler for Answers {
    fn prompt_echo_on(&mut self, _prompt: &CStr) -> Result<CString, ErrorCode> {
        Err(ErrorCode::CONV_ERR)
    }

    fn prompt_echo_off(&mut self, _prompt: &CStr) -> Result<CString, ErrorCode> {
        self.password.take().ok_or(ErrorCode::CONV_ERR)
    }

    fn text_info(&mut self, message: &CStr) {
        println!("{}", message.to_string_lossy());
    }

    fn error_msg(&mut self, message: &CStr) {
        println!("{}", message.to_string_lossy());
    }
}

fn service() -> &'static str {
    let is_installed = SERVICE_FOLDERS
        .iter()
        .any(|folder| Path::new(folder).join(OWN_SERVICE).exists());
    if is_installed { OWN_SERVICE } else { COMMON_SERVICE }
}

fn read_password() -> io::Result<CString> {
    let mut password = Zeroizing::new(Vec::with_capacity(MAX_PASSWORD_BYTES as usize));
    io::stdin().take(MAX_PASSWORD_BYTES).read_to_end(&mut password)?;
    CString::new(password.as_slice()).map_err(|_| io::Error::other("the password holds a zero byte"))
}

fn is_refusal(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::AUTH_ERR
            | ErrorCode::MAXTRIES
            | ErrorCode::PERM_DENIED
            | ErrorCode::USER_UNKNOWN
            | ErrorCode::ACCT_EXPIRED
    )
}

fn check(user: &str, password: CString) -> Result<(), pam_client2::Error> {
    let answers = Answers {
        password: Some(password),
    };
    let mut context = Context::new(service(), Some(user), answers).map_err(|error| error.into_without_payload())?;
    context.authenticate(Flag::NONE)?;
    match context.acct_mgmt(Flag::NONE) {
        // An old password still opens the screen and has to be changed at the next login.
        Err(error) if error.code() == ErrorCode::NEW_AUTHTOK_REQD => {}
        other => other?,
    }
    if let Err(error) = context.reinitialize_credentials(Flag::NONE) {
        eprintln!("Network sign-ins were not renewed: {error}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let user = match User::from_uid(getuid()) {
        Ok(Some(user)) => user.name,
        Ok(None) | Err(_) => {
            eprintln!("The user who runs this program has no account");
            return ExitCode::from(COULD_NOT_CHECK);
        }
    };
    let password = match read_password() {
        Ok(password) => password,
        Err(error) => {
            eprintln!("Could not read the password: {error}");
            return ExitCode::from(COULD_NOT_CHECK);
        }
    };
    match check(&user, password) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if is_refusal(error.code()) => ExitCode::from(WRONG_PASSWORD),
        Err(error) => {
            eprintln!("Could not check the password: {error}");
            ExitCode::from(COULD_NOT_CHECK)
        }
    }
}
