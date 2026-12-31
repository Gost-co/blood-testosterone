use blood_rs::parser::parse;
use blood_rs::check::check;
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let src = std::fs::read_to_string(&path).unwrap();
    let p = parse(&path, &src).unwrap();
    let r = check(&p);
    for d in &r.diagnostics.0 {
        println!("diag: [{}] {} (line {})", d.code, d.message, d.span.line);
    }
    for k in r.fns.keys() { println!("fn: {}", k); }
}
