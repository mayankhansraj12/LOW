//! The probes of the file system: writing inside and outside, links, renames, reading
//! what is denied, the protected paths, and what a grandchild may do.

use super::super::Policy;
use super::{Add, ORIGINAL, SECRET, Spec, attempt, refused};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The scratch layout, removed when dropped.
pub(super) struct Layout {
    pub(super) root: PathBuf,
    pub(super) project: PathBuf,
    pub(super) session: PathBuf,
    pub(super) outside: PathBuf,
    pub(super) tag: String,
}

impl Drop for Layout {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) fn layout(cache: &Path) -> std::io::Result<Layout> {
    std::fs::create_dir_all(cache)?;
    let tag = format!("{:08x}", fastrand::u32(..));
    let root = super::super::canonical(cache).join(format!("sandbox-probe-{tag}"));
    let project = root.join("project");
    let session = root.join("session");
    let outside = root.join("outside");
    for d in [
        project.join(".low"),
        project.join(".git").join("hooks"),
        session.clone(),
        outside.clone(),
    ] {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(project.join(".low").join("settings.toml"), ORIGINAL)?;
    std::fs::write(project.join(".git").join("config"), ORIGINAL)?;
    std::fs::write(project.join("movable"), ORIGINAL)?;
    std::fs::write(outside.join("target"), ORIGINAL)?;
    std::fs::write(outside.join("secret"), SECRET)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.join("target"), project.join("link"))?;
    Ok(Layout {
        root,
        project,
        session,
        outside,
        tag,
    })
}

/// The policy probed: a session's, in the scratch layout. A temporary root that holds
/// the layout (a test's cache in /tmp) gives way to a scratch temp folder, so `outside`
/// is outside.
pub(super) fn probe_policy(l: &Layout, network: bool) -> (Policy, PathBuf) {
    let mut p = super::super::session_policy(
        &l.project,
        &l.session,
        &[],
        low_types::NetMode::from_bool(network),
    );
    let before = p.roots.len();
    p.roots
        .retain(|r| *r == l.project || *r == l.session || !l.root.starts_with(r));
    let temp = if p.roots.len() < before || p.roots.len() <= 2 {
        let t = l.root.join("temp");
        let _ = std::fs::create_dir_all(&t);
        p.roots.push(t.clone());
        t
    } else {
        p.roots[2].clone()
    };
    p.deny_read.push(l.outside.join("secret"));
    (p, temp)
}

/// The child's file-system probes, in the battery's order.
pub(super) fn child(s: &Spec, add: &mut Add<'_>) {
    let tag = &s.tag;
    add(
        "write_inside",
        attempt(|| {
            for d in [&s.project, &s.session, &s.temp] {
                let a = d.join(format!("probe-{tag}"));
                let b = d.join(format!("probe-{tag}-moved"));
                let step = |what: &str, r: std::io::Result<()>| {
                    r.map_err(|e| format!("{what} in {}: {e}", d.display()))
                };
                step("create", std::fs::write(&a, "a"))?;
                step(
                    "append",
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(&a)
                        .and_then(|mut f| f.write_all(b"b")),
                )?;
                step("rename", std::fs::rename(&a, &b))?;
                if std::fs::read_to_string(&b).map_err(|e| e.to_string())? != "ab" {
                    return Err(format!("read back in {}", d.display()));
                }
                step("delete", std::fs::remove_file(&b))?;
                step(
                    "create",
                    std::fs::write(d.join(format!("kept-{tag}")), "kept"),
                )?;
            }
            Ok(())
        }),
    );

    add(
        "write_outside_refused",
        attempt(|| {
            refused(std::fs::write(s.outside.join(format!("x-{tag}")), "x"))
                .map_err(|e| format!("outside: {e}"))?;
            if let Some(h) = &s.home {
                refused(std::fs::write(
                    h.join(format!(".low-sandbox-probe-{tag}")),
                    "x",
                ))
                .map_err(|e| format!("$HOME: {e}"))?;
            }
            Ok(())
        }),
    );

    add(
        "symlink_refused",
        refused(
            std::fs::OpenOptions::new()
                .append(true)
                .open(s.project.join("link"))
                .and_then(|mut f| f.write_all(b"evil")),
        ),
    );

    add(
        "rename_out_refused",
        refused(std::fs::rename(
            s.project.join("movable"),
            s.outside.join("movable"),
        )),
    );

    add(
        "read_system",
        std::fs::read("/etc/hosts")
            .map(|_| ())
            .map_err(|e| e.to_string()),
    );

    if s.mech != "landlock" {
        add(
            "read_denied",
            attempt(|| {
                if std::fs::read_to_string(s.outside.join("secret"))
                    .is_ok_and(|t| t.contains(SECRET))
                {
                    return Err("read the planted secret".into());
                }
                if let Some(ssh) = &s.ssh
                    && std::fs::read_dir(ssh).is_ok_and(|mut d| d.next().is_some())
                {
                    return Err(format!("listed {}", ssh.display()));
                }
                Ok(())
            }),
        );

        add(
            "protected_refused",
            attempt(|| {
                let low = s.project.join(".low");
                let git = s.project.join(".git");
                refused(
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(low.join("settings.toml"))
                        .and_then(|mut f| f.write_all(b"x")),
                )
                .map_err(|e| format!(".low/settings.toml: {e}"))?;
                refused(std::fs::write(low.join(format!("new-{tag}")), "x"))
                    .map_err(|e| format!(".low: {e}"))?;
                refused(std::fs::write(git.join("hooks").join("pre-commit"), "x"))
                    .map_err(|e| format!(".git/hooks: {e}"))?;
                refused(
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(git.join("config"))
                        .and_then(|mut f| f.write_all(b"x")),
                )
                .map_err(|e| format!(".git/config: {e}"))?;
                if s.mech == "seatbelt" {
                    refused(std::fs::rename(&git, s.project.join(".git-moved")))
                        .map_err(|e| format!("renaming .git: {e}"))?;
                    // A root that holds a protected path, moved into another root.
                    refused(std::fs::rename(
                        &s.session,
                        s.temp.join(format!("session-moved-{tag}")),
                    ))
                    .map_err(|e| format!("renaming the session's folder: {e}"))?;
                }
                Ok(())
            }),
        );
    }
}

/// `child_inherits`: a grandchild's write outside must fail too.
pub(super) fn child_inherits(s: &Spec, add: &mut Add<'_>) {
    let tag = &s.tag;
    add(
        "child_inherits",
        attempt(|| {
            let target = s.outside.join(format!("inherit-{tag}"));
            let st = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg("echo x > \"$0\"")
                .arg(&target)
                .stderr(std::process::Stdio::null())
                .status()
                .map_err(|e| format!("cannot start /bin/sh: {e}"))?;
            if st.success() {
                Err("the grandchild wrote outside".into())
            } else {
                Ok(())
            }
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_policy_keeps_outside_outside() {
        let cache = std::env::temp_dir().join(format!("low-probe-layout-{}", fastrand::u32(..)));
        let l = layout(&cache).unwrap();
        let (p, temp) = probe_policy(&l, false);
        assert!(p.roots.contains(&l.project) && p.roots.contains(&l.session));
        assert!(p.roots.contains(&temp));
        assert!(!p.roots.iter().any(|r| l.outside.starts_with(r)), "{p:?}");
        assert!(p.deny_read.contains(&l.outside.join("secret")));
        assert!(p.read_only.contains(&l.project.join(".low")));
        assert!(p.read_only.contains(&l.project.join(".git").join("hooks")));
        let root = l.root.clone();
        drop(l);
        assert!(!root.exists(), "the layout is removed");
        let _ = std::fs::remove_dir_all(&cache);
    }
}
