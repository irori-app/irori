//! Windows: embeds Irori's icon and version details in
//! `irori-bnet-gamelogin.exe` so Explorer and SignPath read
//! `ProductName = "Irori"` and the package version.

fn main() {
    #[cfg(windows)]
    windows::embed(
        "irori-bnet-gamelogin.exe",
        "Irori Battle.net auto-login helper",
    );
}

#[cfg(windows)]
mod windows {
    pub fn embed(file_name: &str, description: &str) {
        println!("cargo:rerun-if-changed=../../packaging/irori.ico");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../packaging/irori.ico")
            .set("ProductName", "Irori")
            .set("FileDescription", description)
            .set("CompanyName", "Irori developers")
            .set("LegalCopyright", "Irori developers. GPL-3.0-or-later.")
            .set("OriginalFilename", file_name)
            .set("InternalName", file_name);
        if let Err(err) = resource.compile() {
            panic!("failed to embed Windows resources in {file_name}: {err}");
        }
    }
}
