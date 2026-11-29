//! `VE-90`: the diff between two commits of a Verdant-hosted Git history is the one `git diff`
//! gives on its mirror, paths, statuses, rename scores and hunks alike (`AUTH-GIT-DIFF`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use verdant_core::vcs_git::{GitHunk, VerdantGitHistory};

fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let o = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    o.stdout
}

fn text(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git(dir, args)).unwrap()
}

fn scratch(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("ve90-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("scratch dir");
    p
}

fn put(root: &Path, path: &str, bytes: &[u8]) {
    let f = root.join(path);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, bytes).unwrap();
}

/// The hunks as `git diff` writes them.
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

#[test]
fn a_diff_between_two_pins_is_the_mirrors_git_diff_ve_90() {
    let src = scratch("src");
    git(&src, &["init", "-q", "-b", "main"]);
    git(&src, &["config", "user.email", "ve90@example.org"]);
    git(&src, &["config", "user.name", "VE-90"]);
    let body: String = (0..80).map(|i| format!("    let v{i} = {i};\n")).collect();
    let source = format!("fn first() {{\n{body}}}\n\nfn second() {{\n{body}}}\n");
    put(&src, "src/lib.rs", source.as_bytes());
    put(&src, "src/same.rs", b"moved\nunchanged\n");
    put(&src, "docs/guide.md", body.as_bytes());
    put(&src, "gone.txt", b"gone\n");
    put(&src, "tail.txt", b"no newline");
    put(&src, "data.bin", b"\0\x01\x02");
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "one"]);
    let from = text(&src, &["rev-parse", "HEAD"]).trim().to_string();
    // Edits far apart, an exact and an inexact rename, an addition, a deletion, a file gaining its
    // last newline, a mode change and a binary edit.
    let edited = source
        .replacen("let v10 = 10;", "let v10 = 11;", 1)
        .replacen("let v70 = 70;", "let v70 = 0;", 2);
    put(&src, "src/lib.rs", edited.as_bytes());
    std::fs::create_dir_all(src.join("lib")).unwrap();
    std::fs::rename(src.join("src/same.rs"), src.join("lib/same.rs")).unwrap();
    std::fs::remove_file(src.join("docs/guide.md")).unwrap();
    put(
        &src,
        "book/guide.md",
        body.replace("v40 = 40", "v40 = 4").as_bytes(),
    );
    std::fs::remove_file(src.join("gone.txt")).unwrap();
    put(&src, "new/added.txt", b"added\n");
    put(&src, "tail.txt", b"no newline\n");
    put(&src, "data.bin", b"\0\x01\x03");
    git(&src, &["add", "-A"]);
    git(&src, &["update-index", "--chmod=+x", "tail.txt"]);
    git(&src, &["commit", "-qm", "two"]);
    let to = text(&src, &["rev-parse", "HEAD"]).trim().to_string();

    let refs = text(
        &src,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
        ],
    );
    let ids: String = text(&src, &["rev-list", "--objects", "--all"])
        .lines()
        .map(|l| format!("{}\n", l.split(' ').next().unwrap()))
        .collect();
    let mut po = Command::new("git")
        .current_dir(&src)
        .args(["pack-objects", "--stdout", "--delta-base-offset", "-q"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    po.stdin.take().unwrap().write_all(ids.as_bytes()).unwrap();
    let pack = po.wait_with_output().unwrap().stdout;
    let (history, _) = VerdantGitHistory::import(pack, &refs, "refs/heads/main").expect("import");

    let diff = history.diff(&from, &to).expect("diff");
    let zero = "0".repeat(from.len());
    let raw: String = diff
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
    assert_eq!(
        raw,
        text(&src, &["diff", "--raw", "--no-abbrev", "-M", &from, &to])
    );
    assert!(diff
        .iter()
        .any(|x| x.status == "R" && x.similarity == Some(100)));
    assert!(diff
        .iter()
        .any(|x| x.status == "R" && x.similarity.is_some_and(|s| s < 100)));
    for x in &diff {
        if x.binary {
            assert!(x.hunks.is_empty(), "{} is binary", x.path);
            continue;
        }
        let mut args = vec![
            "diff",
            "--no-color",
            "-M",
            from.as_str(),
            to.as_str(),
            "--",
            x.path.as_str(),
        ];
        if x.old_path != x.path {
            args.push(x.old_path.as_str());
        }
        let patch = text(&src, &args);
        let hunks = patch
            .find("\n@@")
            .map(|i| patch[i + 1..].to_string())
            .unwrap_or_default();
        assert_eq!(render(&x.hunks), hunks, "{}", x.path);
    }
    assert!(
        history.diff(&from, &zero).is_err(),
        "a missing commit is refused"
    );
    let tree = text(&src, &["rev-parse", "HEAD^{tree}"]);
    assert!(
        history.diff(&from, tree.trim()).is_err(),
        "a tree is not a commit"
    );
    let _ = std::fs::remove_dir_all(&src);
}
