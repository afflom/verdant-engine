//! Unit tests for `vcs_git` (kept apart so the module stays within the ratchet's line limit).

use super::*;
use std::process::Command;

#[test]
fn empty_blob_and_tree_ids_match_git() {
    assert_eq!(
        git_object_id(GitObjectKind::Blob, b""),
        "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
    );
    assert_eq!(
        git_object_id(GitObjectKind::Tree, b""),
        "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    );
}

fn git(dir: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let o = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git");
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    o.stdout
}

/// A repository with a merge, a tag and deltas, packed by Git itself.
fn sample() -> (tempdir::Dir, VerdantGitHistory) {
    let d = tempdir::Dir::new();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    git(p, &["config", "user.email", "t@example.org"]);
    git(p, &["config", "user.name", "T"]);
    let big: String = (0..400).map(|i| format!("line {i}\n")).collect();
    std::fs::write(p.join("a.txt"), &big).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-qm", "one"]);
    git(p, &["checkout", "-qb", "side"]);
    std::fs::write(p.join("a.txt"), format!("{big}side\n")).unwrap();
    git(p, &["commit", "-qam", "side"]);
    git(p, &["checkout", "-q", "main"]);
    std::fs::write(p.join("b.txt"), "b\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-qm", "two"]);
    git(p, &["merge", "-q", "--no-edit", "side"]);
    git(p, &["tag", "-am", "v1", "v1"]);
    let refs = String::from_utf8(git(
        p,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
            "refs/tags",
        ],
    ))
    .unwrap();
    let list = git(p, &["rev-list", "--objects", "--all"]);
    let ids: String = String::from_utf8(list)
        .unwrap()
        .lines()
        .map(|l| format!("{}\n", l.split(' ').next().unwrap()))
        .collect();
    let mut child = Command::new("git")
        .current_dir(p)
        .args(["pack-objects", "--stdout", "--delta-base-offset", "-q"])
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
    (d, h)
}

mod tempdir {
    pub struct Dir(std::path::PathBuf);
    impl Dir {
        pub fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static N: AtomicUsize = AtomicUsize::new(0);
            let p = std::env::temp_dir().join(format!(
                "vgit-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn merges_keep_every_parent() {
    let (_d, h) = sample();
    let r = h.verify().unwrap();
    assert_eq!((r.commits, r.merge_commits, r.refs), (4, 1, 3));
    assert_eq!(
        h.commit_parents(&h.refs["refs/heads/main"]).unwrap().len(),
        2
    );
}

#[test]
fn export_is_a_valid_repository_with_the_same_ids() {
    let (src, h) = sample();
    let out = tempdir::Dir::new();
    h.write_bare_repository(out.path()).unwrap();
    git(out.path(), &["fsck", "--full", "--strict"]);
    let a = git(
        src.path(),
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
            "refs/tags",
        ],
    );
    let b = git(
        out.path(),
        &["for-each-ref", "--format=%(objectname) %(refname)"],
    );
    assert_eq!(a, b);
    assert_eq!(
        git(src.path(), &["rev-list", "--all"]),
        git(out.path(), &["rev-list", "--all"])
    );
}

#[test]
fn sparse_extract_reads_one_directory() {
    let (_d, h) = sample();
    let out = tempdir::Dir::new();
    let n = h
        .extract(&h.refs["refs/heads/main"], "b.txt", out.path())
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(std::fs::read(out.path().join("b.txt")).unwrap(), b"b\n");
}

#[test]
fn tampered_pack_and_missing_ref_are_refused() {
    let (_d, h) = sample();
    let mut bad = h.clone();
    let mid = bad.pack.len() / 2;
    bad.pack[mid] ^= 1;
    assert!(bad.verify().is_err());
    let mut gone = h.clone();
    gone.refs.insert("refs/heads/ghost".into(), "1".repeat(40));
    assert!(gone.verify().is_err());
}

#[test]
fn hosted_history_recovers_from_any_four_of_eight() {
    let (_d, h) = sample();
    let (shards, pin) = h.host("stitch://verdant/t", 4, 8, vec![]).unwrap();
    let back = VerdantGitHistory::recover(&shards[4..], &pin).unwrap();
    assert_eq!(back, h);
    let mut wrong = pin.clone();
    wrong.capsule_kappa = "0".repeat(64);
    assert!(VerdantGitHistory::recover(&shards[..4], &wrong).is_err());
}

#[test]
fn unsafe_entry_names_are_refused() {
    for bad in [
        "", ".", "..", ".git", ".GIT", ".git.", ".git ", "GIT~1", "a/b", "a\\b", "c:d", "a\0b",
    ] {
        assert!(!safe_entry_name(bad), "{bad:?} admitted");
    }
    for good in ["a", ".github", "git", "README", ".gitignore"] {
        assert!(safe_entry_name(good), "{good:?} refused");
    }
}

#[test]
fn crafted_pack_heads_are_refused() {
    // A size varint that never ends past usize, and an offset delta naming itself.
    let mut endless = vec![0x30 | 0x80];
    endless.extend(std::iter::repeat_n(0xff, 16));
    assert!(entry_head(&endless, 0).is_err());
    let self_delta = [0x60u8, 0x00];
    assert!(entry_head(&self_delta, 0).is_err());
    let mut i = 0;
    assert!(delta_varint(&[0xffu8; 16], &mut i).is_err());
}

#[test]
fn duplicate_objects_and_foreign_shards_are_refused() {
    let (_d, h) = sample();
    let (shards, pin) = h.host("stitch://verdant/t", 4, 8, vec![]).unwrap();
    assert!(shards.iter().all(|s| pin.admits(s)));
    let (other, _) = h.host("stitch://verdant/t", 2, 4, vec![]).unwrap();
    assert!(
        !pin.admits(&other[0]),
        "a shard of another geometry admitted"
    );

    // The same object twice: a pack whose header counts one extra copy of its first entry.
    let p = &h.pack;
    let trailer = p.len() - id_len();
    let eh = entry_head(p, FOUR * (TWO + 1)).unwrap();
    let (_, end) = inflate_at(p, eh.data, eh.size).unwrap();
    let first = p[FOUR * (TWO + 1)..end].to_vec();
    let mut body = p[..trailer].to_vec();
    let count = be_u32(&body, EIGHT).unwrap() + 1;
    body[EIGHT..FOUR * (TWO + 1)].copy_from_slice(&count.to_be_bytes());
    body.extend_from_slice(&first);
    let mut sum = Sha1::new();
    sum.update(&body);
    body.extend_from_slice(&sum.finalize());
    let mut dup = h.clone();
    dup.pack = body;
    let err = format!("{:?}", dup.verify().expect_err("duplicate object admitted"));
    assert!(err.contains("twice"), "{err}");
}
