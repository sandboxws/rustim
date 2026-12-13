// I11: a constant that is the default of a const parameter was written in
// braces, `{ LIMIT }`, which Rust does not take there, so `rim import` kept
// the item as Rust. A name is written bare, as Rust writes it.
const LIMIT: usize = 10;

struct Data0<const M: usize = LIMIT>(pub i32);

trait Tr0<T, const LEN: usize = LIMIT> {}

struct Data1<const N: i32 = -1, const ON: bool = true>;
