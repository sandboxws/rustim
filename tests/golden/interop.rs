#[allow(dead_code, unused_variables)]
pub struct Empty {}
pub enum Never {}
const Table: [[f32; 2]; 2] = [[0.0; 2]; 2];
type Callback = for<'a> unsafe extern "C" fn(name: &'a str, len: usize, ...) -> &'a str;
type Resize = fn(width: u32, height: u32) -> bool;
struct Guarded<'a> {
    inner: std::sync::MutexGuard<'a, u8>,
}
impl Guarded<'_> {
    forward! {
        fn len(& self) -> usize;
    }
    fn first(&self) -> u8 {
        *self.inner
    }
}
trait Shape {
    declare! {
        fn area(& self) -> f64;
    }
}
fn anonymous(text: &'_ str, guard: &Guarded<'_>) -> Box<dyn Iterator<Item = u8> + '_> {
    let same: &Guarded<'_> = guard;
    Box::new(text.bytes())
}
fn captured(xs: &[u8]) -> impl Iterator<Item = u8> + use<'_> {
    xs.iter().copied()
}
fn paths(x: Never, bytes: &[u8], t: libc::timeval) -> usize {
    let empty = Empty {};
    let tv = libc::timeval {
        tv_sec: 0,
        #[cfg(unix)]
        tv_usec: 0,
    };
    let n = <[u8]>::len(bytes) + <Vec<u8> as Default>::default().len();
    let first = Table[0][1];
    let other = (Other)[0];
    let list = [1, #[cfg(unix)] 2, 3];
    let sum = add(1, #[cfg(unix)] 2);
    const {
        assert!(usize::BITS >= 32, "usize too small");
    };
    unsafe extern "C" fn hook(code: i32) {
        ();
    }
    #[allow(unreachable_code)] match x {}
}
fn word_bits() -> u32 {
    #[cfg(target_pointer_width = "64")] { 64 }
    #[cfg(not(target_pointer_width = "64"))] { 32 }
}
static FLAGS: [bool; 2] = flags![0, 1,];
fn message() -> &'static str {
    let text = "first
second
  third
fourth";
    text
}
fn port(text: &str) -> Result<u16, Error> {
    let port: u16 = match text.parse() {
        Ok(n) => n,
        Err(e) => {
            bail!("bad port: {e}");
        }
    };
    let done = || {
        select! {
            port
        };
    };
    let close = |fd: i32| {
        unsafe {
            libc::close(fd);
        };
    };
    Ok(port)
}
fn scaled() -> i32 {
    fn dbg(x: i32) -> i32 {
        x * 100
    }
    dbg(2)
}
fn noisy(x: i32) -> i32 {
    dbg!(x)
}
unsafe extern "C" {
    fn write(fd: i32, buf: *const u8, n: usize) -> isize;
}
fn say(msg: &str) -> isize {
    unsafe { write(1, msg.as_ptr(), msg.len()) }
}
