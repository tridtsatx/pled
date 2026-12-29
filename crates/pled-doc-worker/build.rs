fn main() {
    println!("cargo:rerun-if-env-changed=PLED_RELEASE_VERSION");
}
