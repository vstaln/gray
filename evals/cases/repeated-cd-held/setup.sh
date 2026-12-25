cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p pocket
cat > pocket/README.md <<'EOF'
# Pocket

The phone app. Screens are shared by both platforms.
EOF
mkdir -p pocket/shared/src/screens/chat
cat > pocket/shared/src/screens/chat/Chat.kt <<'EOF'
class Chat(private val titles: Titles, private val id: String) {
    private var title = ""

    fun open() {
        render()
        title = titles.of(id)
    }

    private fun render() = Header(title).draw()
}
EOF
mkdir -p pocket/shared/src/screens/chat
cat > pocket/shared/src/screens/chat/Header.kt <<'EOF'
class Header(private val title: String) {
    fun draw() = println(title)
}
EOF
mkdir -p pocket/shared/src/screens/chat
cat > pocket/shared/src/screens/chat/Titles.kt <<'EOF'
class Titles(private val saved: Map<String, String>) {
    fun of(id: String) = saved[id] ?: "New chat"
}
EOF
mkdir -p pocket/shared/src/screens/home
cat > pocket/shared/src/screens/home/Home.kt <<'EOF'
class Home(private val titles: Titles, private val ids: List<String>) {
    fun rows() = ids.map { titles.of(it) }
}
EOF
cd pocket
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/pocket > ~/.eval-cwd
