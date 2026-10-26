// sqlx::migrate! embeds migrations at compile time, and cargo doesn't watch the directory by
// itself: without this, a new migration file doesn't trigger a rebuild, and a binary can ship
// without it (found in RS-22a: n3xu5d ran without 0002's table).
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
