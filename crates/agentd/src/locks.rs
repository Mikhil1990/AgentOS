//! Locks for things that a change touches (D72). A path stands for itself and everything below it.
//! Everybody lines up once with all places of one change and never lines up again while holding, so
//! two changes can never wait for each other. Who came first goes first.

use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Default)]
struct Line {
    next: u64,
    /// Grows with every change that is over: what was planned before may be wrong now.
    over: u64,
    /// In the order of arrival.
    places: Vec<(u64, Vec<PathBuf>)>,
}

#[derive(Default)]
pub struct Locks(Mutex<Line>);

/// A place in the line; it is given up when this is dropped.
pub struct Held<'a>(&'a Locks, u64);

fn meet(a: &[PathBuf], b: &[PathBuf]) -> bool {
    a.iter().any(|x| b.iter().any(|y| x.starts_with(y) || y.starts_with(x)))
}

impl Locks {
    fn line(&self) -> std::sync::MutexGuard<'_, Line> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn line_up(&self, places: Vec<PathBuf>) -> Held<'_> {
        let mut l = self.line();
        l.next += 1;
        let id = l.next;
        l.places.push((id, places));
        Held(self, id)
    }

    pub fn over(&self) -> u64 {
        self.line().over
    }
}

impl Held<'_> {
    /// Nobody before us wants the same.
    pub fn mine(&self) -> bool {
        let l = self.0.line();
        let i = l.places.iter().position(|p| p.0 == self.1).unwrap_or(0);
        !l.places[..i].iter().any(|p| meet(&p.1, &l.places[i].1))
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut l = self.0.line();
        l.places.retain(|p| p.0 != self.1);
        l.over += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_folder_holds_everything_inside() {
        let l = Locks::default();
        let a = l.line_up(p(&["/t/dir"]));
        let b = l.line_up(p(&["/t/dir/x.txt"]));
        let c = l.line_up(p(&["/t/dir2", "/t/y"]));
        let d = l.line_up(p(&["/t"]));
        assert_eq!([a.mine(), b.mine(), c.mine(), d.mine()], [true, false, true, false]);
        drop(a);
        assert!(b.mine() && !d.mine());
        drop(b);
        drop(c);
        assert!(d.mine() && l.over() == 3);
    }

    #[test]
    fn who_came_first_goes_first() {
        let l = Locks::default();
        let a = l.line_up(p(&["/a"]));
        let both = l.line_up(p(&["/a", "/b"]));
        // Free, but the one before wants it too: else that one could wait for ever.
        let b = l.line_up(p(&["/b"]));
        assert!(!both.mine() && !b.mine());
        drop(a);
        assert!(both.mine() && !b.mine());
        drop(both);
        assert!(b.mine());
    }

    #[test]
    fn many_at_once_never_meet_and_never_hang() {
        let l = Locks::default();
        let inside: [std::sync::atomic::AtomicU32; 5] = Default::default();
        std::thread::scope(|s| {
            for n in 0..8usize {
                let (l, inside) = (&l, &inside);
                s.spawn(move || {
                    for k in 0..60 {
                        let (x, y) = ((n * 3 + k) % 5, (n + k * 2) % 5);
                        let h = l.line_up(p(&[&format!("/{x}"), &format!("/{y}")]));
                        while !h.mine() {
                            std::thread::yield_now();
                        }
                        for i in if x == y { vec![x] } else { vec![x, y] } {
                            assert_eq!(inside[i].fetch_add(1, std::sync::atomic::Ordering::SeqCst), 0);
                            std::thread::yield_now();
                            inside[i].fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                        }
                    }
                });
            }
        });
    }
}
