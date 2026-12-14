// R26: a comprehension's clauses reached into the brackets inside them:
// in `vec(x for x in xs if below(x, ..if a then 1 else 2))` the `if` after
// `..` was read as the next clause, and the program refused. That held
// in a call's later arguments, a tuple's later items, an index, an array
// and a struct literal. Spec 7: clauses stand in the comprehension's own
// brackets.
fn below(x: i32, r: std::ops::RangeTo<i32>) -> bool {
    r.contains(&x)
}

fn small(xs: Vec<i32>, strict: bool) -> Vec<i32> {
    {
        let mut out = Vec::new();
        for x in xs {
            if below(x, ..if strict { 10 } else { 20 }) {
                out.push(x);
            }
        }
        out
    }
}

fn heads(rows: Vec<Vec<i32>>, all: bool) -> Vec<i32> {
    {
        let mut out = Vec::new();
        for row in rows {
            if row[..if all { row.len() } else { 1 }]
                .iter()
                .all(|x| *x > 0)
            {
                out.push(row[0]);
            }
        }
        out
    }
}
