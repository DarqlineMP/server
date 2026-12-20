//! Moving a file just written over the one it replaces.

use std::io;
use std::path::Path;
use std::time::Duration;

/// How long a write on the game loop may wait: every player's frames wait with it.
pub(crate) const GAME_LOOP_WAIT: Duration = Duration::from_millis(30);

/// Moves `from` over `to`. On Windows a process that holds either file open without delete sharing, such as an antivirus
/// scanning a file just written, refuses the move, usually for a moment: the move is tried again until the pauses
/// between tries, which block the thread, come to `wait`. On failure both files stay.
pub(crate) fn replace(from: &Path, to: &Path, wait: Duration) -> io::Result<()> {
    let mut left = wait;
    let mut pause = Duration::from_millis(1);
    loop {
        match std::fs::rename(from, to) {
            Err(e) if held_open(&e) && !left.is_zero() => {
                pause = pause.min(left);
                std::thread::sleep(pause);
                left -= pause;
                pause *= 2;
            }
            moved => return moved,
        }
    }
}

// Whether a move failed as it does when another process holds one of the files: ERROR_ACCESS_DENIED for the file
// replaced, ERROR_SHARING_VIOLATION for the file moved.
fn held_open(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32))
}

/// Opens `path` as an antivirus may: until the handle drops, the file can be neither moved nor replaced.
#[cfg(all(test, windows))]
pub(crate) fn hold_open(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2) // FILE_SHARE_READ | FILE_SHARE_WRITE: no FILE_SHARE_DELETE
        .open(path)
        .expect("opened")
}

#[cfg(all(test, windows))]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    fn two_files(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("dlmp-replace-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let (from, to) = (dir.join("next"), dir.join("current"));
        fs::write(&from, b"new").expect("written");
        fs::write(&to, b"old").expect("written");
        (dir, from, to)
    }

    #[test]
    fn a_file_held_open_for_a_moment_is_still_replaced() {
        for source_held in [false, true] {
            let (dir, from, to) = two_files(if source_held { "source" } else { "target" });
            let held = hold_open(if source_held { &from } else { &to });
            assert!(
                fs::rename(&from, &to).is_err(),
                "a plain move is refused while the file is held"
            );
            let release = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                drop(held);
            });
            replace(&from, &to, Duration::from_secs(10)).expect("replaced once the file is let go");
            release.join().expect("released");
            assert_eq!(fs::read(&to).expect("read"), b"new");
            fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn a_file_held_past_the_wait_is_an_error_and_both_stay() {
        let (dir, from, to) = two_files("past");
        let held = hold_open(&to);
        assert!(replace(&from, &to, Duration::from_millis(5)).is_err());
        drop(held);
        assert_eq!(fs::read(&from).expect("read"), b"new");
        assert_eq!(fs::read(&to).expect("read"), b"old");
        fs::remove_dir_all(&dir).ok();
    }
}
