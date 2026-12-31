use blood_rs::parser::parse;
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let src = std::fs::read_to_string(&path).unwrap();
    let p = parse(&path, &src).unwrap();
    for item in &p.items {
        println!("{:#?}", item);
    }
}
