fn main() {
    #[cfg(windows)]
    {
        let ico = std::path::Path::new("../nxnative.ico");
        if ico.is_file() {
            println!("cargo:rerun-if-changed=../nxnative.ico");
            let mut res = winres::WindowsResource::new();
            res.set_icon(ico.to_str().unwrap());
            res.set("ProductName", "nxnative");
            res.set("FileDescription", "nxnative Windows Builder");
            let _ = res.compile();
        }
    }
}
