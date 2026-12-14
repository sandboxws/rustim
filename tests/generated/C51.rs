// C51: a last line `()` makes all before it statements (spec 7), a `rust`
// block too. One that ends in an expression gets the `;` that makes it a
// statement, before any comment after it; one that ends in a `;` or an item
// needs none.
unsafe fn count() -> i32 {
    1
}

fn pick(flag: bool) {
    let unit = match flag {
        true => {
            unsafe { count() }; // the count
        }
        false => (),
    };
    let called = {
        let n = 2;
        n * 3;
    };
    let looped = {
        'outer: loop { break 'outer 1 };
    };
    let declared = {
        fn helper() -> i32 { 1 }
    };
    let stated = {
        let n = 1;
    };
}
