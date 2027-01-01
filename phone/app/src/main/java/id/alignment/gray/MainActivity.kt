package id.alignment.gray

import android.app.Application
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import id.alignment.gray.wire.Local

class Main : Application() {
    override fun onCreate() {
        super.onCreate()
        context = this
    }
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) take(intent)
        setContent { Gray() }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    private fun take(intent: Intent) {
        intent.dataString?.let(App::open)
        App.show(intent.getStringExtra("computer") ?: return, intent.getStringExtra("chat") ?: return)
    }

    override fun onStart() {
        super.onStart()
        Local.activity = this
        App.seen(true)
    }

    override fun onStop() {
        super.onStop()
        Local.activity = null
        App.seen(false)
    }
}
