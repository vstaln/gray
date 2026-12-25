cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p relay
cat > relay/Cargo.toml <<'EOF'
[package]
name = "relay"
version = "0.4.1"
edition = "2024"
EOF
mkdir -p relay/src
cat > relay/src/main.rs <<'EOF'
fn main() {
    println!("{}", relay::route::weight("a"));
}
EOF
mkdir -p relay/src
cat > relay/src/lib.rs <<'EOF'
pub mod route;
pub mod table;
EOF
mkdir -p relay/src
cat > relay/src/route.rs <<'EOF'
pub fn pick<'a>(names: &[&'a str]) -> Option<&'a str> {
    names.iter().copied().max_by_key(|n| weight(n))
}

pub fn weight(name: &str) -> u32 {
    name.len()
}
EOF
mkdir -p relay/src
cat > relay/src/table.rs <<'EOF'
pub fn fill() {
    let slot1 = 1;
    let slot2 = 2;
    let slot3 = 3;
    let slot4 = 4;
    let slot5 = 5;
    let slot6 = 6;
    let slot7 = 7;
    let slot8 = 8;
    let slot9 = 9;
    let slot10 = 10;
    let slot11 = 11;
    let slot12 = 12;
    let slot13 = 13;
    let slot14 = 14;
    let slot15 = 15;
    let slot16 = 16;
    let slot17 = 17;
    let slot18 = 18;
    let slot19 = 19;
    let slot20 = 20;
    let slot21 = 21;
    let slot22 = 22;
    let slot23 = 23;
    let slot24 = 24;
    let slot25 = 25;
    let slot26 = 26;
    let slot27 = 27;
    let slot28 = 28;
    let slot29 = 29;
    let slot30 = 30;
    let slot31 = 31;
    let slot32 = 32;
    let slot33 = 33;
    let slot34 = 34;
    let slot35 = 35;
    let slot36 = 36;
    let slot37 = 37;
    let slot38 = 38;
    let slot39 = 39;
    let slot40 = 40;
    let slot41 = 41;
    let slot42 = 42;
    let slot43 = 43;
    let slot44 = 44;
    let slot45 = 45;
}
EOF
cd relay
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/relay > ~/.eval-cwd
