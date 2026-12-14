//! A simple command as the shell reads it, for deny and ask rules.
//!
//! The classifier's words are already split as the shell splits them (quotes and
//! backslashes gone). From them this takes off what only changes how the program runs:
//! leading `NAME=value` words, wrapper programs and their options (`nice -n 5`,
//! `env -i A=1`, `sudo -u me`, `timeout 10`), and the folder in front of the program
//! (`/usr/bin/git` is `git`). The arguments stay, joined by single spaces.
//!
//! Only deny and ask rules are matched against what this gives, so reading too much as a
//! wrapper can only make them catch more; an allow rule never sees it.

use super::SUBST;

/// The disk ignores case (macOS, Windows): `GIT` runs `git`, `NICE` runs `nice`.
pub(super) const FOLD: bool = cfg!(any(target_os = "macos", windows));

/// How many wrapper forms are kept (`nice nohup env sudo git` has four); the command they
/// finally run is always read, however many there are.
const MAX_FORMS: usize = 8;
/// How many `env -S` strings are read as command lines.
const MAX_SPLITS: usize = 8;

/// A wrapper: a program that runs the command after its options.
struct Wrapper {
    /// Options that take the next word as their value (`-n 5`).
    with_arg: &'static [&'static str],
    /// `NAME=value` words may come before the command (`env A=1 git`, `sudo A=1 git`).
    assigns: bool,
    /// Words before the command that are not options (`timeout`'s duration).
    positional: usize,
}

const fn w(with_arg: &'static [&'static str], assigns: bool, positional: usize) -> Wrapper {
    Wrapper {
        with_arg,
        assigns,
        positional,
    }
}

/// The wrappers, by program name. Left out on purpose: `watch`, `su -c`, `script`,
/// `flock`, `chroot` and the like, whose command is a string or comes after other
/// arguments, and `xargs -I`'s replacement (its command is still read).
fn wrapper(prog: &str) -> Option<Wrapper> {
    Some(match prog {
        "nice" => w(&["-n", "--adjustment"], false, 0),
        "nohup" | "builtin" | "setsid" => w(&[], false, 0),
        // `time` is the shell keyword (`-p`) or `/usr/bin/time` (`-f fmt`, `-o file`).
        "time" => w(&["-f", "-o", "--format", "--output"], false, 0),
        "command" => w(&[], false, 0),
        "exec" => w(&["-a"], false, 0),
        "env" => w(&["-u", "-C", "-P", "--unset", "--chdir"], true, 0),
        "stdbuf" => w(
            &["-i", "-o", "-e", "--input", "--output", "--error"],
            false,
            0,
        ),
        "ionice" => w(
            &["-c", "-n", "-p", "-P", "-u", "--class", "--classdata"],
            false,
            0,
        ),
        "timeout" => w(&["-s", "-k", "--signal", "--kill-after"], false, 1),
        "xargs" => w(
            &[
                "-n",
                "-I",
                "-L",
                "-P",
                "-d",
                "-s",
                "-E",
                "-a",
                "--max-args",
                "--max-procs",
                "--delimiter",
                "--arg-file",
                "--max-chars",
            ],
            false,
            0,
        ),
        "caffeinate" => w(&["-t", "-w"], false, 0),
        // As the classifier reads them: they run the rest as another user.
        "sudo" => w(
            &[
                "-u", "-g", "-p", "-C", "-h", "-U", "-r", "-t", "-T", "-D", "-R", "--user",
                "--group", "--prompt", "--chdir", "--host", "--role", "--type",
            ],
            true,
            0,
        ),
        "doas" => w(&["-u", "-C"], true, 0),
        "pkexec" => w(&["--user"], false, 0),
        _ => return None,
    })
}

/// `NAME=value`.
fn is_assignment(word: &str) -> bool {
    super::assignment(word).is_some()
}

/// A program word without its folder (`/usr/bin/git` is `git`; on Windows also
/// `C:\Git\bin\git.exe` is `git`, its `.exe`, `.cmd`, `.bat` or `.com` dropped).
pub(super) fn program_name(word: &str) -> &str {
    let name = word
        .rsplit(std::path::is_separator)
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(word);
    if cfg!(windows) {
        for ext in [".exe", ".cmd", ".bat", ".com"] {
            let cut = name.len().saturating_sub(ext.len());
            if cut > 0 && name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(ext) {
                return &name[..cut];
            }
        }
    }
    name
}

/// A program word as cmd and PowerShell find it, on every OS: its file name after the
/// last `\` or `/`, with `.exe`, `.cmd`, `.bat` or `.com` dropped (`C:\Git\bin\git.EXE`
/// and `.\gradlew.bat` are `git` and `gradlew`).
pub(super) fn win_program(word: &str) -> &str {
    let name = word
        .rsplit(['\\', '/'])
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(word);
    for ext in [".exe", ".cmd", ".bat", ".com"] {
        let cut = name.len().saturating_sub(ext.len());
        if cut > 0 && name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(ext) {
            return &name[..cut];
        }
    }
    name
}

/// A Windows dialect's form of a command: `prog` and the arguments as the program receives
/// them, joined by single spaces.
pub(super) fn win_join(prog: &str, args: &[String]) -> String {
    let s = join(prog, args);
    if s.contains(SUBST) {
        s.replace(SUBST, "$(…)")
    } else {
        s
    }
}

/// The forms a simple command is read as, outermost first: each wrapper's command line
/// with its own name as the program, then the command it finally runs (the last one, the
/// segment's `norm`). `words` start at the command (shell keywords already off).
pub(super) fn forms(words: &[String]) -> Vec<String> {
    let mut words: Vec<String> = words.to_vec();
    let mut out = Vec::new();
    let mut i = 0;
    let mut splits = 0;
    // Each turn moves `i` past at least one word.
    loop {
        while words.get(i).is_some_and(|a| is_assignment(a)) {
            i += 1;
        }
        let Some(head) = words.get(i) else {
            break;
        };
        let prog = program_name(head);
        let key = if FOLD {
            prog.to_lowercase()
        } else {
            prog.to_string()
        };
        let key = key.as_str();
        // `command -v git` asks where `git` is; it runs nothing.
        if key == "command"
            && words
                .get(i + 1)
                .is_some_and(|a| a.starts_with("-v") || a.starts_with("-V"))
        {
            break;
        }
        let Some(spec) = wrapper(key) else {
            break;
        };
        let kept = out.len() < MAX_FORMS;
        if kept {
            out.push(join(prog, &words[i + 1..]));
        }
        let mut j = i + 1;
        while let Some(a) = words.get(j) {
            if a == "--" {
                j += 1;
                break;
            }
            if key == "env" && splits < MAX_SPLITS {
                // `-S 'git push'`, `-Sgit push`, `--split-string=…`: a command line of its
                // own, read in place of the option.
                let split = if a == "-S" || a == "--split-string" {
                    words.get(j + 1).cloned().map(|s| (s, 2))
                } else {
                    a.strip_prefix("--split-string=")
                        .or_else(|| a.strip_prefix("-S"))
                        .map(|s| (s.to_string(), 1))
                };
                if let Some((s, n)) = split {
                    splits += 1;
                    let parts = shlex::split(&s)
                        .unwrap_or_else(|| s.split_whitespace().map(str::to_string).collect());
                    let end = (j + n).min(words.len());
                    words.splice(j..end, parts);
                    continue;
                }
            }
            // `env -` is `env -i`.
            if (a.starts_with('-') && a.len() > 1) || (key == "env" && a == "-") {
                j += if spec.with_arg.contains(&a.as_str()) {
                    2
                } else {
                    1
                };
            } else if spec.assigns && is_assignment(a) {
                j += 1;
            } else {
                break;
            }
        }
        j = (j + spec.positional).min(words.len());
        if j >= words.len() {
            // The wrapper alone (`nice`, `env A=1`, `timeout 10`): it is the command.
            if kept {
                out.pop();
            }
            break;
        }
        i = j;
    }
    while words.get(i).is_some_and(|a| is_assignment(a)) {
        i += 1;
    }
    match words.get(i) {
        Some(head) => out.push(join(program_name(head), &words[i + 1..])),
        // Only assignments: as the shell splits them.
        None => out.push(words.join(" ")),
    }
    for f in &mut out {
        if f.contains(SUBST) {
            *f = f.replace(SUBST, "$(…)");
        }
    }
    out
}

fn join(prog: &str, args: &[String]) -> String {
    let mut s = prog.to_string();
    for a in args {
        s.push(' ');
        s.push_str(a);
    }
    s
}

/// `form` with its program word lower-cased, when the disk ignores case and that changes
/// it.
pub(super) fn folded(form: &str) -> Option<String> {
    if !FOLD {
        return None;
    }
    let (prog, rest) = match form.find(' ') {
        Some(k) => form.split_at(k),
        None => (form, ""),
    };
    let lower = prog.to_lowercase();
    (lower != prog).then(|| lower + rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(words: &[&str]) -> Vec<String> {
        forms(&words.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn wrappers_come_off_one_by_one() {
        assert_eq!(
            read(&[
                "nice",
                "-n",
                "5",
                "/usr/bin/sudo",
                "-u",
                "me",
                "A=1",
                "git",
                "push"
            ]),
            [
                "nice -n 5 /usr/bin/sudo -u me A=1 git push",
                "sudo -u me A=1 git push",
                "git push"
            ]
        );
        assert_eq!(
            read(&["env", "-S", "nice git", "push"]),
            ["env -S nice git push", "nice git push", "git push"]
        );
        assert_eq!(
            read(&["timeout", "-k", "5", "10s", "git"]),
            ["timeout -k 5 10s git", "git"]
        );
        assert_eq!(read(&["command", "-v", "git"]), ["command -v git"]);
        assert_eq!(read(&["nice"]), ["nice"]);
        assert_eq!(read(&["env", "A=1"]), ["env A=1"]);
        assert_eq!(read(&["A=1", "B=2"]), ["A=1 B=2"]);
        assert_eq!(read(&[]), [""]);
        // `env -S` inside `env -S` is read too, and a runaway chain stops.
        assert_eq!(
            read(&["env", "-S", "env -S 'git push'"]).last().unwrap(),
            "git push"
        );
        let long: Vec<&str> = std::iter::repeat_n("nice", 100).chain(["git"]).collect();
        let f = read(&long);
        assert_eq!(
            (f.len(), f.last().unwrap().as_str()),
            (MAX_FORMS + 1, "git")
        );
    }

    #[test]
    fn only_the_program_word_folds() {
        if FOLD {
            assert_eq!(folded("GIT PUSH").as_deref(), Some("git PUSH"));
            assert_eq!(folded("git push"), None);
            assert_eq!(read(&["NICE", "Git", "push"]).last().unwrap(), "Git push");
        } else {
            assert_eq!(folded("GIT push"), None);
            assert_eq!(read(&["NICE", "Git", "push"]), ["NICE Git push"]);
        }
    }

    #[test]
    fn a_program_is_its_file_name() {
        assert_eq!(program_name("/usr/bin/git"), "git");
        assert_eq!(program_name("./git"), "git");
        assert_eq!(program_name("git"), "git");
        assert_eq!(program_name("/"), "/");
        assert_eq!(program_name(""), "");
        if cfg!(windows) {
            assert_eq!(program_name(r"C:\Git\bin\git.EXE"), "git");
            assert_eq!(program_name(".exe"), ".exe");
        }
        // The Windows dialects read Windows' paths on every OS.
        assert_eq!(win_program(r"C:\Git\bin\git.EXE"), "git");
        assert_eq!(win_program(r".\gradlew.bat"), "gradlew");
        assert_eq!(win_program("npm.cmd"), "npm");
        assert_eq!(win_program(".exe"), ".exe");
        assert_eq!(win_program(r"C:\"), r"C:\");
    }
}
