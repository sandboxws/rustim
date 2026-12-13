const Table: [u8; 4] = [1, 2, 3, 4];

fn f<'c>(v: &'c u64) {
    println!("{} {:>3}", Table[0], Table[1]);
    println!("{}", Vec::<&'c u64>::with_capacity(1).len());
    println!("{}", Vec::<Box<dyn std::fmt::Debug + 'c>>::new().len());
}
