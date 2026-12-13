// C29: the code in braces of a format string did not know the lifetimes of
// an impl nested in a type body, only those of the type.
struct Wrap<'a>(&'a str);

impl<'a, 'b> PartialEq<Wrap<'b>> for Wrap<'a> {
    fn eq(&self, other: &Wrap<'b>) -> bool {
        let n = format!("{}", Vec::<&'b str>::new().len());
        n.is_empty()
    }
}
