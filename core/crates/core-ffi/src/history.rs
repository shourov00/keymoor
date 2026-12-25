use crate::{fail, run, Result, Terminal};
use std::sync::Arc;

const MARK: char = '\u{1e}';
/// In `sh`, because the login shell may be fish.
const READ: &str = "sh -c 'for f in .bash_history .zsh_history .zhistory .ash_history .local/share/fish/fish_history; do \
    [ -r \"$HOME/$f\" ] && printf \"\\n\\036\\n\" && tail -n 3000 \"$HOME/$f\"; done; true'";

#[uniffi::export]
impl Terminal {
    /// Returns how many commands were new. Nothing is changed on the server.
    pub async fn import_history(self: Arc<Self>) -> Result<u32> {
        run(async move {
            let (Some(host), Some(c)) = (self.host_id(), self.ssh()) else { return fail("This works only while connected by SSH.") };
            let (_, out) = c.exec(READ, b"", 8 << 20).await?;
            let new = self.store().import_commands(&host, &commands(&String::from_utf8_lossy(&out)))?;
            self.forget_loaded_history();
            Ok(new)
        })
        .await
    }
}

/// Commands with the time they were run. Without one, their place in the file stands for it, so
/// they come after all with a time.
fn commands(text: &str) -> Vec<(String, i64)> {
    let mut found = vec![];
    for file in text.split(MARK).skip(1) {
        let (mut time, mut skips) = (None, false);
        let mut fish: Option<String> = None;
        for (i, line) in file.lines().enumerate() {
            // A command over several lines is of no use as a suggestion.
            let (continues, was) = (line.ends_with('\\'), skips);
            skips = continues;
            if was || continues || line.is_empty() {
                continue;
            }
            let (command, at) = if let Some(t) = line.strip_prefix('#').and_then(|t| t.parse().ok()) {
                time = Some(t);
                continue;
            } else if let Some(c) = line.strip_prefix("- cmd: ") {
                fish = (!c.contains("\\n")).then(|| c.replace("\\\\", "\\"));
                continue;
            } else if let Some(t) = line.strip_prefix("  when: ") {
                let Some(c) = fish.take() else { continue };
                (c, t.trim().parse().ok())
            } else if line.starts_with("  paths:") || line.starts_with("    - ") {
                continue;
            } else if let Some((t, c)) = line.strip_prefix(": ").and_then(|l| l.split_once(';')) {
                (c.to_owned(), t.split(':').next().and_then(|t| t.parse().ok()))
            } else {
                (line.to_owned(), time.take())
            };
            // A leading space keeps a command out of the history, as in the shell.
            if !command.starts_with(' ') {
                found.push((command, at.unwrap_or(i as i64)));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_files_of_bash_zsh_and_fish() {
        let text = "greeting of the server\n\n\u{1e}\nls -l\n#1700000000\nuptime\n secret thing\nfor i in 1 2; do \\\n  echo $i; \\\ndone\n\
            \n\u{1e}\n: 1700000100:0;git status\n: 1700000200:3;echo a;echo b\n\
            \n\u{1e}\n- cmd: cd /srv\n  when: 1700000300\n  paths:\n    - /srv\n- cmd: echo one\\ntwo\n  when: 1700000400\n";
        let expected = [("ls -l", 1), ("uptime", 1700000000), ("git status", 1700000100), ("echo a;echo b", 1700000200), ("cd /srv", 1700000300)];
        assert_eq!(commands(text), expected.map(|(c, t)| (c.to_owned(), t)));
    }
}
