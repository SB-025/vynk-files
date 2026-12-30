//! What decides how fast many small files are copied: `cargo run --profile fast -p vynk-core --example smallcopy`
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use windows::Win32::Storage::FileSystem::{COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, MOVE_FILE_FLAGS, MoveFileExW};
use windows::core::PCWSTR;

const N: usize = 5000;
const FOLDERS: usize = 50;

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn copy(a: &Path, b: &Path) {
    unsafe { CopyFileExW(PCWSTR(wide(a).as_ptr()), PCWSTR(wide(b).as_ptr()), None, None, None, COPY_FILE_FAIL_IF_EXISTS).unwrap() }
}

fn each(lanes: usize, f: impl Fn(usize, usize) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for lane in 0..lanes {
            let (next, f) = (&next, &f);
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= N {
                        return;
                    }
                    f(lane, i);
                }
            });
        }
    });
}

fn main() {
    let d = tempfile::tempdir().unwrap();
    let (flat, tree) = (d.path().join("flat"), d.path().join("tree"));
    fs::create_dir(&flat).unwrap();
    for k in 0..FOLDERS {
        fs::create_dir_all(tree.join(k.to_string())).unwrap();
    }
    let in_tree = |i: usize| PathBuf::from((i / (N / FOLDERS)).to_string()).join(format!("{i}.txt"));
    each(8, |_, i| {
        fs::write(flat.join(format!("{i}.txt")), vec![b'x'; 4000]).unwrap();
        fs::write(tree.join(in_tree(i)), vec![b'x'; 4000]).unwrap();
    });
    let mut n = 0;
    let mut fresh = || {
        n += 1;
        let to = d.path().join(format!("to{n}"));
        fs::create_dir(&to).unwrap();
        to
    };
    for round in 0..2 {
        for lanes in [8, 16] {
            let to = fresh();
            let t = Instant::now();
            each(lanes, |_, i| copy(&flat.join(format!("{i}.txt")), &to.join(format!("{i}.txt"))));
            println!("{round} flat, straight       {lanes:>2}: {:>5} ms", t.elapsed().as_millis());

            let to = fresh();
            let t = Instant::now();
            (0..lanes).for_each(|l| fs::create_dir(to.join(format!("~{l}"))).unwrap());
            each(lanes, |l, i| {
                let (name, side) = (format!("{i}.txt"), to.join(format!("~{l}")));
                copy(&flat.join(&name), &side.join(&name));
                unsafe { MoveFileExW(PCWSTR(wide(&side.join(&name)).as_ptr()), PCWSTR(wide(&to.join(&name)).as_ptr()), MOVE_FILE_FLAGS(0)).unwrap() };
            });
            (0..lanes).for_each(|l| fs::remove_dir(to.join(format!("~{l}"))).unwrap());
            println!("{round} flat, side folders   {lanes:>2}: {:>5} ms", t.elapsed().as_millis());

            for (how, spread) in [("in order", false), ("spread  ", true)] {
                let to = fresh();
                let t = Instant::now();
                (0..FOLDERS).for_each(|k| fs::create_dir(to.join(k.to_string())).unwrap());
                let per = N / FOLDERS;
                each(lanes, |_, i| {
                    let i = if spread { (i % FOLDERS) * per + i / FOLDERS } else { i };
                    copy(&tree.join(in_tree(i)), &to.join(in_tree(i)));
                });
                println!("{round} 50 folders, {how} {lanes:>2}: {:>5} ms", t.elapsed().as_millis());
            }
        }
    }
}
