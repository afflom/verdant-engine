//! `VE-87`: a change is committed on a Verdant-hosted Git history inside Verdant, and Git agrees
//! with every object it wrote (`AUTH-GIT-OBJECT-FORMAT`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use verdant_core::vcs_git::VerdantGitHistory;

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
    String::from_utf8(git(dir, args))
        .unwrap()
        .trim()
        .to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("ve87-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("scratch dir");
    p
}

#[test]
fn a_change_is_committed_on_a_hosted_history_inside_verdant_ve_87() {
    let src = scratch("src");
    git(&src, &["init", "-q", "-b", "main"]);
    git(&src, &["config", "user.email", "ve87@example.org"]);
    git(&src, &["config", "user.name", "VE-87"]);
    let big: String = (0..400).map(|i| format!("row {i}\n")).collect();
    std::fs::create_dir_all(src.join("a/b")).unwrap();
    std::fs::create_dir_all(src.join("gone")).unwrap();
    std::fs::write(src.join("a/b/big.txt"), &big).unwrap();
    std::fs::write(src.join("a/run.sh"), "echo one\n").unwrap();
    std::fs::write(src.join("gone/only.txt"), "only\n").unwrap();
    std::fs::write(src.join("a.txt"), "sorted before the a/ tree\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(src.join("a/run.sh"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "one"]);
    std::fs::write(src.join("a/b/big.txt"), format!("{big}two\n")).unwrap();
    git(&src, &["commit", "-qam", "two"]);
    git(&src, &["tag", "v1"]);

    let refs = text(
        &src,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
            "refs/tags",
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
    let before = history.refs["refs/heads/main"].clone();

    // Put a new nested file, change an executable file (its mode is kept), and remove the only file
    // of a directory (the directory goes).
    let changes = vec![
        ("a/c/new.txt".to_string(), Some(b"new\n".to_vec())),
        ("a/run.sh".to_string(), Some(b"echo two\n".to_vec())),
        ("gone/only.txt".to_string(), None),
    ];
    let who = "Verdant Observer <stitch://verdant/observer>";
    let (next, commit) = history
        .commit_changes(
            "refs/heads/main",
            &changes,
            "Three changes\n",
            who,
            1_764_374_400,
        )
        .expect("commit");
    assert_eq!(next.refs["refs/heads/main"], commit);
    assert_eq!(next.refs["refs/tags/v1"], history.refs["refs/tags/v1"]);

    // The hosted result recovers from parity shards alone.
    let (shards, pin) = next
        .host("stitch://verdant/ve87-sample", 4, 8, vec![])
        .expect("host");
    let back = VerdantGitHistory::recover(&shards[4..], &pin).expect("recover");
    assert_eq!(back, next);

    // VE-88: the maintainer's Prism id signs the new pin and the pin it follows.
    let (parent_shards, parent) = history
        .host("stitch://verdant/ve87-sample", 4, 8, vec![])
        .expect("host parent");
    let pin_dir = scratch("pin");
    std::fs::write(pin_dir.join("pin.json"), pin.to_json().unwrap()).unwrap();
    let o = Command::new("node")
        .current_dir(super::repo_root())
        .arg("crates/conformance/tests/engine/check-pin-signature.mjs")
        .arg(pin_dir.join("pin.json"))
        .arg(&parent.capsule_kappa)
        .output()
        .expect("run check-pin-signature.mjs");
    assert!(
        o.status.success()
            && String::from_utf8_lossy(&o.stdout)
                .contains("pin-signature: VERIFIED stitch://verdant/ve87-sample"),
        "pin signature check failed: stdout={} stderr={}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );

    // VE-89: the forge page makes the same change in the browser's WebAssembly build of this code
    // and writes exactly the capsule, shards and pin the native commit and hosting give.
    let forge = scratch("forge");
    for (side, shards, p) in [
        ("parent", &parent_shards, &parent),
        ("expected", &shards, &pin),
    ] {
        let d = forge.join(side);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("pin.json"), p.to_json().unwrap()).unwrap();
        for s in shards {
            std::fs::write(
                d.join(format!("shard-{}.stch", s.index)),
                s.to_binary_stch2(),
            )
            .unwrap();
        }
    }
    let o = Command::new("node")
        .current_dir(super::repo_root())
        .arg("crates/conformance/tests/engine/check-forge.mjs")
        .arg(&forge)
        .output()
        .expect("run check-forge.mjs");
    assert!(
        o.status.success()
            && String::from_utf8_lossy(&o.stdout)
                .contains("forge: VERIFIED stitch://verdant/ve87-sample"),
        "forge check failed: stdout={} stderr={}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );

    // Git accepts every object, and making the same change with Git gives the same tree.
    let bare = scratch("bare");
    back.write_bare_repository(&bare).expect("export");
    git(&bare, &["fsck", "--full", "--strict"]);
    assert_eq!(text(&bare, &["rev-parse", "main^"]), before);
    assert_eq!(
        text(&bare, &["log", "-1", "--format=%an <%ae>|%at|%s", "main"]),
        format!("{who}|1764374400|Three changes")
    );
    std::fs::create_dir_all(src.join("a/c")).unwrap();
    std::fs::write(src.join("a/c/new.txt"), "new\n").unwrap();
    std::fs::write(src.join("a/run.sh"), "echo two\n").unwrap();
    git(&src, &["rm", "-q", "gone/only.txt"]);
    git(&src, &["add", "."]);
    assert_eq!(
        text(&src, &["write-tree"]),
        text(&bare, &["rev-parse", "main^{tree}"])
    );
    assert!(text(&bare, &["ls-tree", "main", "a/run.sh"]).starts_with("100755 "));

    // Refused: a tag or unknown ref, a missing file, an unsafe path, a change to nothing, an identity
    // that is not `<name> <<address>>`.
    for (branch, change, who, why) in [
        ("refs/tags/v1", ("x.txt", Some(&b"x"[..])), who, "a tag"),
        (
            "refs/heads/none",
            ("x.txt", Some(&b"x"[..])),
            who,
            "an unknown branch",
        ),
        ("refs/heads/main", ("nope.txt", None), who, "a missing file"),
        (
            "refs/heads/main",
            (".git/config", Some(&b"x"[..])),
            who,
            "an unsafe path",
        ),
        (
            "refs/heads/main",
            ("a.txt", Some(&b"sorted before the a/ tree\n"[..])),
            who,
            "no change",
        ),
        (
            "refs/heads/main",
            ("x.txt", Some(&b"x"[..])),
            "nobody",
            "a bad identity",
        ),
        (
            "refs/heads/main",
            ("a/b", Some(&b"x"[..])),
            who,
            "a directory",
        ),
        (
            "refs/heads/main",
            ("a.txt/x", Some(&b"x"[..])),
            who,
            "a path through a file",
        ),
    ] {
        let c = vec![(change.0.to_string(), change.1.map(<[u8]>::to_vec))];
        assert!(
            history.commit_changes(branch, &c, "m", who, 1).is_err(),
            "{why} was committed"
        );
    }

    for d in [src, bare, pin_dir] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// `VE-94`: the forge commits on a large history without doubling its pack in memory, so a
/// history up to most of a 32-bit WebAssembly memory still takes a write in the browser.
#[test]
fn a_browser_write_grows_a_large_pack_in_place_ve_94() {
    let src = scratch("large");
    git(&src, &["init", "-q", "-b", "main"]);
    git(&src, &["config", "user.email", "ve94@example.org"]);
    git(&src, &["config", "user.name", "VE-94"]);
    // 32 MiB that DEFLATE cannot shrink (xorshift64), so the pack is as large as the blob.
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let blob: Vec<u8> = (0..(32usize << 20) / 8)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()
        })
        .collect();
    std::fs::write(src.join("big.bin"), &blob).unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "large"]);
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
        .args(["pack-objects", "--stdout", "-q"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    po.stdin.take().unwrap().write_all(ids.as_bytes()).unwrap();
    let pack = po.wait_with_output().unwrap().stdout;
    let pack_len = pack.len();
    let (history, _) = VerdantGitHistory::import(pack, &refs, "refs/heads/main").expect("import");
    let changes = vec![(
        "forge/import/summary.json".to_string(),
        Some(b"{}\n".to_vec()),
    )];
    let who = "Verdant Observer <stitch://verdant/observer>";
    let (next, _) = history
        .commit_changes("refs/heads/main", &changes, "Summary\n", who, 1_764_374_400)
        .expect("commit");
    let (parent_shards, parent) = history
        .host("stitch://verdant/ve94-large", 4, 8, vec![])
        .expect("host parent");
    let (_, pin) = next
        .host("stitch://verdant/ve94-large", 4, 8, vec![])
        .expect("host");
    let d = scratch("large-forge");
    std::fs::write(d.join("pin.json"), parent.to_json().unwrap()).unwrap();
    for s in &parent_shards[..4] {
        std::fs::write(
            d.join(format!("shard-{}.stch", s.index)),
            s.to_binary_stch2(),
        )
        .unwrap();
    }
    let o = Command::new("node")
        .current_dir(super::repo_root())
        .arg("crates/conformance/tests/engine/check-forge-large.mjs")
        .arg(&d)
        .arg(pack_len.to_string())
        .arg(&pin.capsule_kappa)
        .output()
        .expect("run check-forge-large.mjs");
    assert!(
        o.status.success()
            && String::from_utf8_lossy(&o.stdout)
                .contains("forge-large: VERIFIED stitch://verdant/ve94-large"),
        "large forge write failed: stdout={} stderr={}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let _ = std::fs::remove_dir_all(&src);
    let _ = std::fs::remove_dir_all(&d);
}

/// `VE-95`, `VE-96`: a write creates a branch at the head of another, as `git branch <new> <from>` does,
/// in Verdant and in the browser alike, and refuses a name Git refuses.
#[test]
fn a_write_creates_a_branch_from_another_ve_95() {
    use verdant_core::vcs_git::check_branch_name;
    let src = scratch("branch");
    git(&src, &["init", "-q", "-b", "main"]);
    git(&src, &["config", "user.email", "ve95@example.org"]);
    git(&src, &["config", "user.name", "VE-95"]);
    std::fs::write(src.join("a.txt"), "one\n").unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "one"]);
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
        .args(["pack-objects", "--stdout", "-q"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    po.stdin.take().unwrap().write_all(ids.as_bytes()).unwrap();
    let pack = po.wait_with_output().unwrap().stdout;
    let (history, _) = VerdantGitHistory::import(pack, &refs, "refs/heads/main").expect("import");
    let main = history.refs["refs/heads/main"].clone();
    let branch = "refs/heads/claude/browser-kernel-stack";
    let changes = vec![("b.txt".to_string(), Some(b"two\n".to_vec()))];
    let who = "Verdant Observer <stitch://verdant/observer>";
    let (next, commit) = history
        .commit_changes_from(
            branch,
            Some("refs/heads/main"),
            &changes,
            "Branch\n",
            who,
            1_764_374_400,
        )
        .expect("commit on a new branch");
    assert_eq!(next.refs["refs/heads/main"], main, "main moved");
    assert_eq!(next.refs[branch], commit);

    // Refusals: an existing branch named with `from`, a missing `from`, and names Git refuses.
    assert!(history
        .commit_changes_from(
            "refs/heads/main",
            Some("refs/heads/main"),
            &changes,
            "x\n",
            who,
            1
        )
        .is_err());
    assert!(history
        .commit_changes_from(branch, Some("refs/heads/gone"), &changes, "x\n", who, 1)
        .is_err());
    assert!(history
        .commit_changes(branch, &changes, "x\n", who, 1)
        .is_err());
    let names = [
        "refs/heads/claude/browser-kernel-stack",
        "refs/heads/feature-1",
        "refs/heads/a..b",
        "refs/heads/x.lock",
        "refs/heads/.hidden",
        "refs/heads/a b",
        "refs/heads/a~1",
        "refs/heads/a^",
        "refs/heads/a:b",
        "refs/heads/a?",
        "refs/heads/a*",
        "refs/heads/a[",
        "refs/heads/a\\b",
        "refs/heads/a@{1}",
        "refs/heads/a//b",
        "refs/heads/a/",
        "refs/heads/a.",
        "refs/heads/@",
        "refs/heads/a\tb",
        "refs/tags/v1",
    ];
    for n in names {
        let git_ok = n.starts_with("refs/heads/")
            && Command::new("git")
                .args(["check-ref-format", n])
                .status()
                .unwrap()
                .success();
        assert_eq!(
            check_branch_name(n).is_ok(),
            git_ok,
            "{n}: Verdant and git check-ref-format disagree"
        );
    }

    // The browser forge makes the same branch and gives the same capsule.
    let (parent_shards, parent) = history
        .host("stitch://verdant/ve95-branch", 4, 8, vec![])
        .expect("host parent");
    let (_, pin) = next
        .host("stitch://verdant/ve95-branch", 4, 8, vec![])
        .expect("host");
    let d = scratch("branch-forge");
    std::fs::write(d.join("pin.json"), parent.to_json().unwrap()).unwrap();
    std::fs::write(d.join("expected.json"), pin.to_json().unwrap()).unwrap();
    for s in &parent_shards[..4] {
        std::fs::write(
            d.join(format!("shard-{}.stch", s.index)),
            s.to_binary_stch2(),
        )
        .unwrap();
    }
    let o = Command::new("node")
        .current_dir(super::repo_root())
        .arg("crates/conformance/tests/engine/check-forge-branch.mjs")
        .arg(&d)
        .arg(&pin.capsule_kappa)
        .output()
        .expect("run check-forge-branch.mjs");
    assert!(
        o.status.success()
            && String::from_utf8_lossy(&o.stdout)
                .contains("forge-branch: VERIFIED stitch://verdant/ve95-branch"),
        "forge branch write failed: stdout={} stderr={}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );

    // Git agrees: the new branch's parent is main, and main is where it was.
    let bare = scratch("branch-bare");
    next.write_bare_repository(&bare).expect("export");
    git(&bare, &["fsck", "--full", "--strict"]);
    assert_eq!(
        text(&bare, &["rev-parse", "claude/browser-kernel-stack^"]),
        main
    );
    assert_eq!(text(&bare, &["rev-parse", "main"]), main);
    for p in [&src, &d, &bare] {
        let _ = std::fs::remove_dir_all(p);
    }
}
