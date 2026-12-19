// A calculator in one screen: a tokenizer, a parser that knows
// precedence, and an evaluator, with errors all the way through.

#[derive(Clone, Copy)]
enum Token {
    Num(f64),
    Sym(char),
}

enum Expr {
    Num(f64),
    Bin(Box<Expr>, char, Box<Expr>),
}

impl Expr {
    fn eval(&self) -> Result<f64, String> {
        match self {
            Expr::Num(n) => Ok(*n),
            Expr::Bin(lhs, op, rhs) => {
                let (a, b) = (lhs.eval()?, rhs.eval()?);
                match op {
                    '+' => Ok(a + b),
                    '-' => Ok(a - b),
                    '*' => Ok(a * b),
                    '/' if b == 0.0 => Err("division by zero".to_string()),
                    _ => Ok(a / b),
                }
            }
        }
    }
}

fn tokenize(src: &str) -> Result<Vec<Token>, String> {
    let mut tokens = vec![];
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut num = c.to_string();
            while let Some(&d) = chars.peek()
                && (d.is_ascii_digit() || d == '.')
            {
                num.push(d);
                chars.next();
            }

            tokens.push(Token::Num(
                num.parse().map_err(|_| format!("bad number `{num}`"))?,
            ));
        } else if "+-*/()".contains(c) {
            tokens.push(Token::Sym(c));
        } else if !c.is_whitespace() {
            return Err(format!("unexpected `{c}`"));
        }
    }

    Ok(tokens)
}

type Parsed = Result<Expr, String>;

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.peek();
        self.pos += 1;
        token
    }

    /// Operands joined by any of `ops`, grouped from the left.
    fn chain(&mut self, ops: &str, operand: fn(&mut Parser) -> Parsed) -> Parsed {
        let mut lhs = operand(self)?;
        while let Some(Token::Sym(op)) = self.peek()
            && ops.contains(op)
        {
            self.pos += 1;
            lhs = Expr::Bin(Box::new(lhs), op, Box::new(operand(self)?));
        }

        Ok(lhs)
    }

    fn sum(&mut self) -> Parsed {
        self.chain("+-", Parser::product)
    }
    fn product(&mut self) -> Parsed {
        self.chain("*/", Parser::atom)
    }

    fn atom(&mut self) -> Parsed {
        match self.next() {
            Some(Token::Num(n)) => Ok(Expr::Num(n)),
            Some(Token::Sym('(')) => {
                let inner = self.sum()?;
                match self.next() {
                    Some(Token::Sym(')')) => Ok(inner),
                    _ => Err("expected `)`".to_string()),
                }
            }
            Some(Token::Sym(c)) => Err(format!("unexpected `{c}`")),
            None => Err("unexpected end".to_string()),
        }
    }
}

fn calc(src: &str) -> Result<f64, String> {
    let mut parser = Parser {
        tokens: tokenize(src)?,
        pos: 0,
    };
    let expr = parser.sum()?;
    match parser.next() {
        None => expr.eval(),
        Some(_) => Err("more input after the end".to_string()),
    }
}

fn main() {
    let inputs = [
        "1 + 2 * 3",
        "(1 + 2) * 3",
        "1.5 * 4 - 0.5",
        "1 / (2 - 2)",
        "2 +",
        "2 ^ 3",
    ];

    for src in inputs {
        match calc(src) {
            Ok(value) => {
                println!("{src:<14} = {value}");
            }
            Err(e) => {
                println!("{src:<14} error: {e}");
            }
        }
    }
}
