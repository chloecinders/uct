fn main() {
    println!("cargo:rerun-if-env-changed=UCT_UPDATE_URL");
    println!("cargo:rerun-if-changed=assets/misc/icon.ico");
    println!("cargo:rerun-if-changed=assets/misc/icon.rc");
    embed_resource::compile("assets/misc/icon.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
