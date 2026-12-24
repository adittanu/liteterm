//! Gives the Windows program its icon and version details.

fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("icons/icon.ico", "1");
        res.set("ProductName", "LiteTerm");
        res.set("FileDescription", "LiteTerm");
        res.set("LegalCopyright", "Copyright (c) Adit Tanu");
        res.compile().expect("add the icon to the program");
    }
}
