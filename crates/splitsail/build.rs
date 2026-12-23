fn main() {
    println!("cargo:rerun-if-changed=../../assets/splitsail.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../../assets/splitsail.ico").set("ProductName", "Splitsail").set("FileDescription", "Splitsail");
    r.compile().expect("Windows resources");
}
