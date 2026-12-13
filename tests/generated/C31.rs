// C31: a constant or static that the file declares was a value after a dot
// that follows a module, but not after `::`: `m1::Lim6.len()` gave
// `m1::Lim6::len()`, and `m1::m2.Lim8.1` gave `m1::m2::Lim8::1`.
const limit: i32 = 1;
const Table: [i32; 2] = [1, 2];

mod m1 {
    pub const lim5: i32 = 3;
    pub const Lim6: [i32; 2] = [1, 2];

    pub fn g1() -> usize {
        self::lim5.pow(2) as usize + self::Lim6.len() + super::limit.abs() as usize
    }

    pub mod m2 {
        pub const Lim8: (i32, i32) = (1, 2);
    }
}

fn g2() -> usize {
    let a = m1::lim5.pow(2);
    let b = crate::Table.len();
    let c = m1::m2::Lim8.1;
    let d = crate::m1::m2::Lim8.0;
    m1::Lim6.len()
}
