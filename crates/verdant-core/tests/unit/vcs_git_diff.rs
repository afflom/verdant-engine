//! Unit tests for the diff of a hosted history (VE-90): `git diff` itself is the oracle.

use super::*;
use std::process::Command;

fn git(dir: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let o = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git");
    assert!(
        o.status.success() || args.first() == Some(&"diff"),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    o.stdout
}

struct Dir(std::path::PathBuf);
impl Dir {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "vgit-diff-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The hunks as `git diff` writes them, from the first `@@` on.
fn render(hunks: &[GitHunk]) -> String {
    let r = |s: usize, c: usize| {
        if c == 1 {
            s.to_string()
        } else {
            format!("{s},{c}")
        }
    };
    let mut out = String::new();
    for h in hunks {
        let sec = if h.section.is_empty() {
            String::new()
        } else {
            format!(" {}", h.section)
        };
        out += &format!(
            "@@ -{} +{} @@{sec}\n",
            r(h.old_start, h.old_count),
            r(h.new_start, h.new_count)
        );
        for l in &h.lines {
            out += &format!("{}{}\n", l.op, l.text);
            if l.no_eol {
                out += "\\ No newline at end of file\n";
            }
        }
    }
    out
}

fn git_hunks(old: &str, new: &str) -> String {
    let d = Dir::new();
    std::fs::write(d.0.join("a"), old).unwrap();
    std::fs::write(d.0.join("b"), new).unwrap();
    let out =
        String::from_utf8(git(&d.0, &["diff", "--no-index", "--no-color", "a", "b"])).unwrap();
    out.find("\n@@")
        .map(|i| out[i + 1..].to_string())
        .unwrap_or_default()
}

#[test]
fn line_hunks_are_git_diffs() {
    let body: String = (0..40).map(|i| format!("    line {i};\n")).collect();
    let cases = [
        ("", "a\nb\n"),
        ("a\nb\n", ""),
        ("a\nb\nc\n", "a\nB\nc\n"),
        ("one\ntwo", "one\ntwo\n"),
        ("x\n", "x"),
        // The indent heuristic slides the added block to start at its blank line.
        (
            "fn a() {\n    one();\n}\n\nfn c() {\n    three();\n}\n",
            "fn a() {\n    one();\n}\n\nfn b() {\n    two();\n}\n\nfn c() {\n    three();\n}\n",
        ),
        // Two changes far apart are two hunks, each headed by its function line.
        (
            &format!("fn first() {{\n{body}}}\nfn second() {{\n{body}}}\n"),
            &format!(
                "fn first() {{\n{}}}\nfn second() {{\n{}}}\n",
                body.replace("line 20", "line X"),
                body.replace("line 5;", "line Y;")
            ),
        ),
    ];
    for (old, new) in cases {
        let ours = render(&diff_lines(old.as_bytes(), new.as_bytes()));
        assert_eq!(ours, git_hunks(old, new), "{old:?} -> {new:?}");
    }
}

#[test]
fn hunk_numbering_is_unified() {
    let h = diff_lines(b"", b"a\nb\nc\nd\n");
    assert_eq!(
        (
            h[0].old_start,
            h[0].old_count,
            h[0].new_start,
            h[0].new_count
        ),
        (0, 0, 1, 4)
    );
    let h = diff_lines(b"a\nb\nc\n", b"a\nc\n");
    assert_eq!(
        (
            h[0].old_start,
            h[0].old_count,
            h[0].new_start,
            h[0].new_count
        ),
        (1, 3, 1, 2)
    );
    let h = diff_lines(b"a\n\xff\n", b"a\n");
    assert_eq!(h[0].lines[1].hex.as_deref(), Some("ff"));
}

/// A history whose last commit modifies, adds, removes, renames exactly and inexactly, changes
/// a type and a mode, and edits a binary file.
fn sample() -> (Dir, VerdantGitHistory, String, String) {
    let d = Dir::new();
    let p = d.0.clone();
    git(&p, &["init", "-q", "-b", "main"]);
    git(&p, &["config", "user.email", "t@example.org"]);
    git(&p, &["config", "user.name", "T"]);
    let long: String = (0..60).map(|i| format!("long line {i}\n")).collect();
    let w = |f: &str, b: &[u8]| {
        let f = p.join(f);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, b).unwrap();
    };
    w("keep.txt", b"keep\n");
    w("edit.txt", b"a\nb\nc\n");
    w("gone.txt", b"gone\n");
    w("src/moved.rs", b"moved\nexactly\n");
    w("src/fuzzy.rs", long.as_bytes());
    w("link", b"target\n");
    w("run.sh", b"#!/bin/sh\n");
    w("blob.bin", b"\0\x01\x02");
    git(&p, &["add", "."]);
    git(&p, &["commit", "-qm", "one"]);
    let from = String::from_utf8(git(&p, &["rev-parse", "HEAD"]))
        .unwrap()
        .trim()
        .to_string();
    w("edit.txt", b"a\nB\nc\n");
    std::fs::remove_file(p.join("gone.txt")).unwrap();
    w("new/added.txt", b"added\n");
    std::fs::create_dir_all(p.join("lib")).unwrap();
    std::fs::rename(p.join("src/moved.rs"), p.join("lib/moved.rs")).unwrap();
    std::fs::remove_file(p.join("src/fuzzy.rs")).unwrap();
    w(
        "lib/renamed.rs",
        long.replace("line 30", "line thirty").as_bytes(),
    );
    std::fs::remove_file(p.join("link")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("keep.txt", p.join("link")).unwrap();
    w("blob.bin", b"\0\x01\x03");
    git(&p, &["add", "-A"]);
    git(&p, &["update-index", "--chmod=+x", "run.sh"]);
    git(&p, &["commit", "-qm", "two"]);
    let to = String::from_utf8(git(&p, &["rev-parse", "HEAD"]))
        .unwrap()
        .trim()
        .to_string();
    let refs = String::from_utf8(git(
        &p,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
        ],
    ))
    .unwrap();
    let ids: String = String::from_utf8(git(&p, &["rev-list", "--objects", "--all"]))
        .unwrap()
        .lines()
        .map(|l| format!("{}\n", l.split(' ').next().unwrap()))
        .collect();
    let mut child = Command::new("git")
        .current_dir(&p)
        .args(["pack-objects", "--stdout", "-q"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(ids.as_bytes())
        .unwrap();
    let pack = child.wait_with_output().unwrap().stdout;
    let (h, _) = VerdantGitHistory::import(pack, &refs, "refs/heads/main").unwrap();
    (d, h, from, to)
}

#[test]
fn tree_diff_is_git_diff_raw_with_renames() {
    let (d, h, from, to) = sample();
    let ours = h.diff(&from, &to).unwrap();
    let zero = "0".repeat(from.len());
    let raw: String = ours
        .iter()
        .map(|x| {
            let st = x
                .similarity
                .map_or(x.status.clone(), |s| format!("R{s:03}"));
            let paths = if x.status == "R" {
                format!("{}\t{}", x.old_path, x.path)
            } else {
                x.path.clone()
            };
            format!(
                ":{} {} {} {} {st}\t{paths}\n",
                x.old_mode.as_deref().unwrap_or("000000"),
                x.new_mode.as_deref().unwrap_or("000000"),
                x.old_blob.as_deref().unwrap_or(&zero),
                x.new_blob.as_deref().unwrap_or(&zero),
            )
        })
        .collect();
    let expected = String::from_utf8(git(
        &d.0,
        &["diff", "--raw", "--no-abbrev", "-M", &from, &to],
    ))
    .unwrap();
    assert_eq!(raw, expected);
    let by = |p: &str| ours.iter().find(|x| x.path == p).unwrap();
    assert_eq!(by("lib/moved.rs").similarity, Some(100));
    assert!(by("blob.bin").binary && by("blob.bin").hunks.is_empty());
    assert_eq!(
        render(&by("edit.txt").hunks),
        "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n"
    );
    let patch = String::from_utf8(git(
        &d.0,
        &[
            "diff",
            "--no-color",
            "-M",
            &from,
            &to,
            "--",
            "lib/renamed.rs",
            "src/fuzzy.rs",
        ],
    ))
    .unwrap();
    let tail = &patch[patch.find("\n@@").unwrap() + 1..];
    assert_eq!(render(&by("lib/renamed.rs").hunks), tail);
}

#[test]
fn a_diff_names_commits() {
    let (_d, h, from, _) = sample();
    let tree = String::from_utf8(git(&_d.0, &["rev-parse", "HEAD^{tree}"])).unwrap();
    assert!(h.diff(&from, tree.trim()).is_err());
    assert!(h.diff(&from, &"0".repeat(from.len())).is_err());
}
