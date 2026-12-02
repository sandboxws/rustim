//! Items of every kind.
#![allow(unused)]
use std::collections::{HashMap, HashSet as Set};
use std::io::{self, Read, Write};
use std::fmt::*;
pub use crate::inner::helper as aid;
pub(crate) use inner::hidden;
pub const LIMIT: usize = 10;
static mut COUNT: u32 = 0;
pub static NAME: &str = "x";
pub type Pairs<K, V> = Vec<(K, V)>;
/// A header with attributes and mixed visibility.
#[derive(Debug, Clone)]
#[repr(C)]
pub struct Header {
    /// Magic number.
    pub magic: u32,
    pub(crate) flags: u8,
    #[allow(dead_code)]
    reserved: [u8; 3],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Id(pub u64);
struct Unit;
struct Phantom<T>(std::marker::PhantomData<T>);
#[derive(Debug, PartialEq)]
pub enum Token<'a> {
    /// An identifier.
    Ident(&'a str),
    Number { value: f64, raw: &'a str },
    Eof,
}
impl<'a> Token<'a> {
    pub fn is_eof(&self) -> bool {
        matches!(self, Token::Eof)
    }
}
pub trait Visitor<T>: Debug + Send
where
    T: Clone,
{
    type Output: Default;
    const DEPTH: usize = 8;
    fn visit(&mut self, item: &T) -> Self::Output;
    fn done(self) -> bool {
        true
    }
    async fn later(&self) -> u8;
}
unsafe trait Marker {}
unsafe impl Marker for Unit {}
impl<T: Clone + Debug + Send> Visitor<T> for Vec<T> {
    type Output = usize;
    fn visit(&mut self, item: &T) -> usize {
        self.push(item.clone());
        self.len()
    }
    async fn later(&self) -> u8 {
        0
    }
}
impl Header {
    pub const fn empty() -> Self {
        Header {
            magic: 0,
            flags: 0,
            reserved: [0; 3],
        }
    }
    pub unsafe fn raw(&self) -> *const u8 {
        self as *const Header as *const u8
    }
    fn boxed(self: Box<Self>) -> u32 {
        self.magic
    }
}
pub extern "C" fn callback(code: i32) -> i32 {
    code + 1
}
unsafe extern "C" {
    fn strlen(s: *const u8) -> usize;
    pub static environ: *const *const u8;
}
pub mod inner {
    pub fn helper() -> u8 {
        1
    }
    pub(in crate::inner) fn hidden() {
        todo!();
    }
    #[cfg(test)]
    mod rim_tests {
        #[allow(unused_imports)]
        use super::*;
        #[test]
        fn helper_returns_one() {
            assert_eq!(helper(), 1);
        }
    }
}
#[cfg(test)]
mod rim_tests {
    #[allow(unused_imports)]
    use super::*;
    #[test]
    fn limit_is_ten() {
        assert_eq!(LIMIT, 10);
    }
    #[test]
    fn limit_is_ten_() {
        assert!(LIMIT > 9, "limit was {LIMIT}");
    }
}
