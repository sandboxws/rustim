// R24: the code in the braces of a format string did not know the loop
// labels around it: `"{continue outer}"` was refused, and in
// `"{break checked}"` the label was read as the value of the `break`. The
// code is read where the string is, with the labels in scope there.
fn sums(rows: Vec<Vec<i32>>) -> Vec<i32> {
    let mut out = Vec::new();
    'outer: for row in rows {
        let mut sum = 0;
        for x in row {
            sum += if x < 0 {
                format!("{}", continue 'outer).len() as i32
            } else {
                x
            };
        }
        out.push(sum);
    }
    out
}

fn verdict(x: i32) -> &'static str {
    'checked: {
        if x < 0 {
            println!("negative{}", break 'checked "bad");
        }
        "good"
    }
}
