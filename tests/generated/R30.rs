// R30: a macro called with a path among the members of a type,
// `lazy_static.lazy_static!` or `strum.with_names!`, was read as a field or
// a variant: "expected `:`", or "fields must come before methods" after a
// method. Only a macro named by one word was a member; any path is now.
struct Counter {
    n: u32,
}

impl Counter {
    lazy_static::lazy_static! { static ref ZERO: u32 = 0; }

    fn get(&self) -> u32 {
        self.n
    }

    forward::forward!(len, is_empty);
}

enum Level {
    Low,
    High,
}

impl Level {
    strum::with_names! {
        Low High
    }
}
