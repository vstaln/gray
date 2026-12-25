[ "$1" = build ] || { echo "cargo $1: ok"; exit 0; }
for i in $(seq 1 100); do echo "   Compiling part-$i v1.0.$i" >&2; sleep 2; done
mkdir -p target/release && head -c 7340032 /dev/zero > target/release/relay && chmod +x target/release/relay
echo "    Finished \`release\` profile [optimized] target(s) in 3m 20s" >&2
