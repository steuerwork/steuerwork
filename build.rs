// `sqlx::migrate!` embeds the files in `migrations/`, but Cargo doesn't
// know about them: without this, a new migration would not trigger a rebuild.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
