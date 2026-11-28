//! `VE-82`: a Git repository's complete history hosted in VerdantVcs and mirrored back with
//! every object id unchanged (`AUTH-GIT-OBJECT-FORMAT`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use verdant_core::vcs_git::{git_object_id, GitObjectKind, VerdantGitHistory};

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

fn scratch(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("ve82-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("scratch dir");
    p
}

const REFS: &[&str] = &[
    "for-each-ref",
    "--format=%(objectname) %(refname)",
    "refs/heads",
    "refs/tags",
];

#[test]
fn git_history_hosted_and_mirrored_with_unchanged_ids_ve_82() {
    let catalog: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(super::repo_root().join("catalogs/git/git-object-format.json"))
            .expect("catalog"),
    )
    .expect("catalog parses");
    let known = &catalog["objectId"]["knownIds"];
    assert_eq!(git_object_id(GitObjectKind::Blob, b""), known["emptyBlob"]);
    assert_eq!(git_object_id(GitObjectKind::Tree, b""), known["emptyTree"]);

    let src = scratch("src");
    git(&src, &["init", "-q", "-b", "main"]);
    git(&src, &["config", "user.email", "ve82@example.org"]);
    git(&src, &["config", "user.name", "VE-82"]);
    let big: String = (0..500).map(|i| format!("row {i}\n")).collect();
    std::fs::create_dir_all(src.join("sdk/npm")).unwrap();
    std::fs::write(src.join("sdk/npm/a.txt"), &big).unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "one"]);
    git(&src, &["checkout", "-qb", "side"]);
    std::fs::write(src.join("sdk/npm/a.txt"), format!("{big}side\n")).unwrap();
    git(&src, &["commit", "-qam", "side"]);
    git(&src, &["checkout", "-q", "main"]);
    std::fs::write(src.join("b.txt"), "b\n").unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "two"]);
    git(&src, &["merge", "-q", "--no-edit", "side"]);
    git(&src, &["tag", "-am", "v1", "v1"]);

    let refs = String::from_utf8(git(&src, REFS)).unwrap();
    let ids: String = String::from_utf8(git(&src, &["rev-list", "--objects", "--all"]))
        .unwrap()
        .lines()
        .map(|l| format!("{}\n", l.split(' ').next().unwrap()))
        .collect();
    let mut pack_objects = Command::new("git")
        .current_dir(&src)
        .args(["pack-objects", "--stdout", "--delta-base-offset", "-q"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    pack_objects
        .stdin
        .take()
        .unwrap()
        .write_all(ids.as_bytes())
        .unwrap();
    let pack = pack_objects.wait_with_output().unwrap().stdout;

    let (history, report) =
        VerdantGitHistory::import(pack, &refs, "refs/heads/main").expect("import");
    assert_eq!(
        (report.commits, report.merge_commits, report.refs),
        (4, 1, 3)
    );
    let main = history.refs["refs/heads/main"].clone();
    assert_eq!(history.commit_parents(&main).unwrap().len(), 2);

    let (shards, pin) = history
        .host("stitch://verdant/ve82-sample", 4, 8, vec![])
        .expect("host");
    let back = VerdantGitHistory::recover(&shards[4..], &pin).expect("recover from parity shards");
    assert_eq!(back, history);

    let mut wrong = pin.clone();
    wrong.capsule_kappa = "0".repeat(64);
    assert!(
        VerdantGitHistory::recover(&shards[..4], &wrong).is_err(),
        "wrong pinned SHA-256 accepted"
    );
    let mut flipped = history.clone();
    let mid = flipped.pack.len() / 2;
    flipped.pack[mid] ^= 1;
    assert!(flipped.verify().is_err(), "flipped pack byte accepted");
    let mut ghost = history.clone();
    ghost.refs.insert("refs/heads/ghost".into(), "1".repeat(40));
    assert!(ghost.verify().is_err(), "missing ref target accepted");
    assert!(
        VerdantGitHistory::import(
            history.pack.clone(),
            "1111111111111111111111111111111111111111 refs/remotes/x",
            "refs/remotes/x"
        )
        .is_err(),
        "a ref outside branches, tags and pull request heads was accepted"
    );

    let out = scratch("extract");
    assert_eq!(back.extract(&main, "sdk/npm", &out).unwrap(), 1);
    assert_eq!(
        std::fs::read(out.join("sdk/npm/a.txt")).unwrap(),
        format!("{big}side\n").as_bytes()
    );

    let bare = scratch("bare");
    back.write_bare_repository(&bare).expect("export");
    git(&bare, &["fsck", "--full", "--strict"]);
    assert_eq!(git(&src, REFS), git(&bare, REFS));
    assert_eq!(
        git(&src, &["rev-list", "--all"]),
        git(&bare, &["rev-list", "--all"])
    );

    for d in [src, out, bare] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn browser_holds_kernel_shards_and_exchanges_them_with_a_peer_ve_83() {
    let src = scratch("ve83-src");
    git(&src, &["init", "-q", "-b", "main"]);
    git(&src, &["config", "user.email", "ve83@example.org"]);
    git(&src, &["config", "user.name", "VE-83"]);
    let body: String = (0..4000).map(|i| format!("kernel row {i}\n")).collect();
    std::fs::write(src.join("k.txt"), &body).unwrap();
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "kernel"]);
    let refs = String::from_utf8(git(&src, REFS)).unwrap();
    let ids: String = String::from_utf8(git(&src, &["rev-list", "--objects", "--all"]))
        .unwrap()
        .lines()
        .map(|l| format!("{}\n", l.split(' ').next().unwrap()))
        .collect();
    let mut pack_objects = Command::new("git")
        .current_dir(&src)
        .args(["pack-objects", "--stdout", "-q"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    pack_objects
        .stdin
        .take()
        .unwrap()
        .write_all(ids.as_bytes())
        .unwrap();
    let pack = pack_objects.wait_with_output().unwrap().stdout;
    let (history, _) = VerdantGitHistory::import(pack, &refs, "refs/heads/main").expect("import");
    let (shards, pin) = history
        .host("stitch://verdant/ve83-sample", 4, 8, vec![])
        .expect("host");

    let hosted = scratch("ve83-hosted");
    for s in &shards {
        std::fs::write(
            hosted.join(format!("shard-{}.stch", s.index)),
            s.to_binary_stch2(),
        )
        .unwrap();
    }
    std::fs::write(hosted.join("pin.json"), pin.to_json().unwrap()).unwrap();

    let o = Command::new("node")
        .current_dir(super::repo_root())
        .arg("crates/conformance/tests/engine/check-stitch-kernel.mjs")
        .arg(&hosted)
        .output()
        .expect("run check-stitch-kernel.mjs");
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success()
            && stdout.contains("stitch-kernel: VERIFIED stitch://verdant/ve83-sample"),
        "browser kernel custody failed: stdout={stdout} stderr={}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(stdout.contains("imported=8 peer-filled=4"), "{stdout}");

    for d in [src, hosted] {
        let _ = std::fs::remove_dir_all(d);
    }
}
