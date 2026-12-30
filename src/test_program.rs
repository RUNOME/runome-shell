//! Small programs that stand in for the real ones in tests.

use std::{
    env, fs,
    io::Write,
    ops::Deref,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// A shell script that is gone after the test.
pub struct TestProgram(PathBuf);

impl TestProgram {
    pub fn new(name: &str, script: &str) -> Self {
        let file = env::temp_dir().join(format!("runome-{name}-{}", std::process::id()));
        // A file this process writes itself cannot run while another test starts a program.
        let mut writer = Command::new("install")
            .args(["-m", "700", "/dev/stdin"])
            .arg(&file)
            .stdin(Stdio::piped())
            .spawn()
            .expect("every computer has the install program");
        let mut input = writer.stdin.take().expect("the input is a pipe");
        write!(input, "#!/bin/sh\n{script}\n").expect("the script is taken");
        drop(input);
        let status = writer.wait().expect("the program was started");
        assert!(status.success(), "the folder for temporary files is not writable");
        Self(file)
    }
}

impl Deref for TestProgram {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestProgram {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0) {
            eprintln!("A test program stays: {error}");
        }
    }
}
