cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p courier
cat > courier/Cargo.toml <<'EOF'
[workspace]
members = ["engine/*", "apps/*"]
EOF
mkdir -p courier/engine/wire
cat > courier/engine/wire/Cargo.toml <<'EOF'
[package]
name = "courier-wire"
version = "0.4.1"
edition = "2024"
EOF
mkdir -p courier/engine/wire/src
cat > courier/engine/wire/src/lib.rs <<'EOF'
pub mod send;
pub mod backoff;
EOF
mkdir -p courier/engine/wire/src
cat > courier/engine/wire/src/backoff.rs <<'EOF'
pub const ATTEMPTS: u32 = 2;

pub fn wait_ms(attempt: u32) -> u64 {
    250 * 2u64.pow(attempt)
}
EOF
mkdir -p courier/engine/wire/src
cat > courier/engine/wire/src/send.rs <<'EOF'
use crate::backoff::{ATTEMPTS, wait_ms};

pub fn send(mut once: impl FnMut() -> bool) -> bool {
    for attempt in 0..=ATTEMPTS {
        if once() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(wait_ms(attempt)));
    }
    false
}
EOF
mkdir -p courier/apps/term
cat > courier/apps/term/Cargo.toml <<'EOF'
[package]
name = "courier"
version = "0.4.1"
edition = "2024"
EOF
mkdir -p courier/apps/term/src
cat > courier/apps/term/src/main.rs <<'EOF'
fn main() {
    println!("courier");
}
EOF
mkdir -p courier/docs
cat > courier/docs/providers.md <<'EOF'
# Providers

Requests are retried in `src/provider/retry.rs`. The number of retries is `MAX_RETRIES`.
EOF
cd courier
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/courier > ~/.eval-cwd
