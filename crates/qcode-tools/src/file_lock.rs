//! Per-file async locks for mutating filesystem tools.
//!
//! `write_file`, `edit_file` and `apply_patch` read a file, compute the new
//! content and write it back. Two calls targeting the same file must not
//! interleave in that window, while calls on different files may overlap. The
//! engine schedules adjacent writes together and relies on these locks to
//! serialize the ones that share a target.
//!
//! The registry is process-wide: two sessions writing the same file also wait
//! for each other. Locks are `tokio::sync::Mutex` (not `std::sync::Mutex`)
//! because a guard is held across `spawn_blocking` awaits; blocking a runtime
//! thread on it would stall the current-thread runtime the GUI uses.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Weak<AsyncMutex<()>>>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<PathBuf, Weak<AsyncMutex<()>>>> {
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Key that makes two spellings of the same file share one lock. Resolved
/// paths are already absolute and canonical for the existing part; Windows is
/// case-insensitive, so fold case there.
fn lock_key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(path.as_os_str().to_string_lossy().to_lowercase())
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

fn lock_for(key: &Path) -> Arc<AsyncMutex<()>> {
    let mut map = registry().lock().expect("file lock registry poisoned");
    if let Some(existing) = map.get(key).and_then(Weak::upgrade) {
        return existing;
    }
    // Drop entries whose lock has no holder or waiter left, so a long session
    // touching many files does not grow the map forever.
    map.retain(|_, weak| weak.strong_count() > 0);
    let lock = Arc::new(AsyncMutex::new(()));
    map.insert(key.to_path_buf(), Arc::downgrade(&lock));
    lock
}

/// Lock one target for the whole read-modify-write window. Hold the guard until
/// the write has landed; dropping it early reopens the race.
pub(crate) async fn lock(path: &Path) -> OwnedMutexGuard<()> {
    lock_for(&lock_key(path)).lock_owned().await
}

/// Lock several targets at once. Keys are acquired in sorted order so two
/// multi-file writes cannot deadlock waiting on each other's files.
pub(crate) async fn lock_all(paths: &[PathBuf]) -> Vec<OwnedMutexGuard<()>> {
    let mut keys: Vec<PathBuf> = paths.iter().map(|path| lock_key(path)).collect();
    keys.sort();
    keys.dedup();
    let mut guards = Vec::with_capacity(keys.len());
    for key in &keys {
        guards.push(lock_for(key).lock_owned().await);
    }
    guards
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn same_path_waits_and_other_path_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");

        let held = lock(&a).await;
        // A different file is free while `a` is held.
        let other = tokio::time::timeout(Duration::from_millis(200), lock(&b))
            .await
            .expect("another file must not wait on a's lock");
        drop(other);

        // The same file waits until the guard is released.
        let waiter = tokio::spawn({
            let a = a.clone();
            async move {
                let _guard = lock(&a).await;
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiter.is_finished(), "same file must serialize");
        drop(held);
        tokio::time::timeout(Duration::from_millis(200), waiter)
            .await
            .expect("waiter should proceed once released")
            .unwrap();
    }

    #[tokio::test]
    async fn multi_file_locks_in_different_orders_do_not_deadlock() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");

        let first = tokio::spawn({
            let paths = vec![a.clone(), b.clone()];
            async move {
                let _guards = lock_all(&paths).await;
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        });
        let second = tokio::spawn({
            let paths = vec![b.clone(), a.clone()];
            async move {
                let _guards = lock_all(&paths).await;
            }
        });

        tokio::time::timeout(Duration::from_secs(2), async {
            first.await.unwrap();
            second.await.unwrap();
        })
        .await
        .expect("sorted acquisition must not deadlock");
    }
}
