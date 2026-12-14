const SIZE: usize = 4;

fn scratch() -> *mut [u8; SIZE] {
    &raw mut const { [0; SIZE] }
}

fn table() -> *const [u8; SIZE] {
    &raw const const { [1; SIZE] }
}
