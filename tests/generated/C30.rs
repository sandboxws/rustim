// C30: the `where` clause of a type alias was written after the type, which
// Rust takes only for an associated type: "where clauses are not allowed
// after the type for type aliases". It goes where Rust takes it, wherever
// it is written.
type Pairs<K, V> where K: Ord = Vec<(K, V)>;
type Table<T> where T: Clone = Vec<T>;

trait Store {
    type Item<T> where T: Copy;
}

impl Store for i32 {
    type Item<T> = Vec<T> where T: Copy;
}

impl Store for u8 {
    type Item<T> = Vec<T> where T: Copy;
}
