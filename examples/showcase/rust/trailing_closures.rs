// A closure after the call is its last argument, so an API that
// takes a closure reads like a block of the language.
use std::thread;

type Handler = Box<dyn Fn(&str) -> String>;

struct Events {
    handlers: Vec<(&'static str, Handler)>,
}

impl Events {
    fn on(&mut self, event: &'static str, handler: impl Fn(&str) -> String + 'static) {
        self.handlers.push((event, Box::new(handler)));
    }

    fn emit(&self, event: &str, payload: &str) {
        for (name, handler) in &self.handlers {
            if *name == event {
                println!("{event}: {}", handler(payload));
            }
        }
    }
}

type Tried<T> = Result<T, String>;

fn retry<T>(times: u32, mut attempt: impl FnMut(u32) -> Tried<T>) -> Tried<T> {
    let mut last = Err("never tried".to_string());
    for n in 1..=times {
        last = attempt(n);
        if last.is_ok() {
            break;
        }
    }

    last
}

fn main() {
    let mut events = Events { handlers: vec![] };
    events.on("signup", |user| format!("welcome, {user}!"));
    events.on("signup", |user| {
        let address = format!("{user}@example.com");
        format!("sent a confirmation to {address}")
    });

    events.emit("signup", "ada");

    let answer = retry(3, |n| {
        println!("attempt {n}");
        if n < 3 {
            Err(format!("attempt {n} failed"))
        } else {
            Ok(n * 14)
        }
    });

    println!("{answer:?}");

    let worker = thread::spawn(move || {
        let total: u64 = (1..=1_000).sum();
        total
    });

    println!("worker: {}", worker.join().unwrap());
}
