use std::fmt::Debug;

fn f(a: *const (dyn Debug + Send), b: *mut (dyn Iterator<Item = i32> + 'static)) {
    let c: *const (dyn Sync + Send) = todo!();
}
