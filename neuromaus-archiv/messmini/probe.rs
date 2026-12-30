mod testlauf;
mod testumgebung;
fn main(){ assert!(testlauf::parallel(&std::env::current_dir().unwrap(),None).unwrap()); }
