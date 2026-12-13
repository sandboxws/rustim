// C32: brackets after a constant or static that the file declares were
// indexing only after its name alone, not behind a module: `m1.Lim6[0]`
// gave `m1::Lim6::<0>`.
const Table: [i32; 2] = [1, 2];

mod m1 {
    pub const Lim6: [i32; 2] = [1, 2];
    pub static lim7: [u8; 3] = [1, 2, 3];

    pub mod m2 {
        pub const Lim8: [i32; 1] = [9];
    }
}

fn g2() -> i32 {
    let a = crate::Table[1];
    let b = m1::lim7[2];
    let c = m1::m2::Lim8[0];
    let d = crate::m1::Lim6[a as usize];
    m1::Lim6[0] + c + d + b as i32
}
