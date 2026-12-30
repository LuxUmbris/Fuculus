use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn shell(line: &str, root: &Path) -> Command {
    let (program, flag) = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
    let mut command = Command::new(program);
    command.arg(flag).arg(line).current_dir(root);
    command
}

pub fn format(command: &str, root: &Path, text: &str) -> Result<String, String> {
    let mut child = shell(command, root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let input = text.to_string();
    std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let done = child.wait_with_output().map_err(|e| e.to_string())?;
    if !done.status.success() {
        return Err(String::from_utf8_lossy(&done.stderr).lines().next().unwrap_or("formatter failed").to_string());
    }
    String::from_utf8(done.stdout).map_err(|e| e.to_string())
}
