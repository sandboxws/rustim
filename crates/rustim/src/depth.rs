//! A budget for nesting.
//!
//! The parser is a recursive descent parser, and what it builds is walked
//! recursively by the emitter: a program nested deeply enough would end the
//! process with a stack overflow, which no caller can catch. So nesting is
//! counted, and past the limit it is an ordinary error.
//!
//! One level of nesting (parentheses, a block, a call inside an argument)
//! costs [`LEVEL`]. One more link of a chain (`a + b + c`, `a.b().c()`),
//! which costs no stack to parse but makes the tree one deeper, costs 1.
//!
//! The count is per thread and not per parser, because the code inside the
//! braces of a format string is parsed by a parser of its own.
//!
//! The limit is set for an optimized build, where the deepest program that
//! is allowed takes a fraction of the 2 MB that a thread has by default.
//! A build without optimization takes many times more stack for the same
//! program: there, and wherever the stack is small, do the work inside
//! [`with_room`].

use std::cell::Cell;

thread_local!(static USED: Cell<u32> = const { Cell::new(0) });

/// The whole budget: 100 levels, or a chain of 800 links, or a mix.
pub const LIMIT: u32 = 800;
pub const LEVEL: u32 = 8;

/// Part of the budget, given back when this is dropped.
pub struct Held(u32);

impl Held {
    /// Take `cost` more. False if the budget does not have it.
    pub fn more(&mut self, cost: u32) -> bool {
        USED.with(|used| {
            let now = used.get() + cost;
            if now > LIMIT {
                return false;
            }
            used.set(now);
            self.0 += cost;
            true
        })
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        USED.with(|used| used.set(used.get() - self.0));
    }
}

/// The stack that [`with_room`] gives: room for the deepest program that is
/// allowed, several times over, also without optimization. It is address
/// space, and only what is used of it is ever memory.
pub const STACK: usize = 256 * 1024 * 1024;

/// Run `work` on a thread with [`STACK`] of stack, and wait for it. Where
/// there are no threads (WebAssembly) the work is done where it is called.
pub fn with_room<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    if cfg!(target_family = "wasm") {
        return work();
    }
    std::thread::scope(|scope| {
        match std::thread::Builder::new().name("rustim".into()).stack_size(STACK).spawn_scoped(scope, work) {
            Ok(thread) => thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(e) => panic!("cannot start a thread: {e}"),
        }
    })
}

/// Take `cost` of the budget, or `None` if that much is not left.
pub fn hold(cost: u32) -> Option<Held> {
    let mut held = Held(0);
    held.more(cost).then_some(held)
}
