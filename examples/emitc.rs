use blood_rs::check::check;
use blood_rs::codegen::generate;
use blood_rs::parser::parse;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let test_mode = args.iter().any(|a| a == "--test");
    let path = args.iter().filter(|a| !a.starts_with("--")).nth(1).expect("usage: emitc [--test] <file.blood>");
    let src = std::fs::read_to_string(path).unwrap();
    let p = parse(path, &src).unwrap();
    let r = check(&p);
    print!("{}", blood_rs::runtime::PRAGMAS);
    println!("{}", generate(&p, &r, test_mode, &src));
}
