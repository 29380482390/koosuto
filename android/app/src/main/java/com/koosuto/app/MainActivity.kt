package com.koosuto.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.navigation.compose.*
import com.koosuto.app.ui.*
import com.koosuto.app.ui.theme.KoosutoTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val core = (application as KoosutoApp).core
        setContent {
            var mode by remember { mutableStateOf("system") }
            var status by remember { mutableStateOf("Opening library…") }
            LaunchedEffect(core) {
                runCatching {
                    withContext(Dispatchers.IO) {
                        val engine = core.await()
                        val settings = JSONObject(engine.getSettingsJson())
                        settings.optString("themeOverride", "system") to engine.getLibraryEntries().size
                    }
                }.onSuccess { (theme, count) ->
                    mode = theme
                    status = "$count titles"
                }.onFailure { status = "Unable to open library: ${it.message}" }
            }
            KoosutoTheme(mode) {
                val nav = rememberNavController()
                val current by nav.currentBackStackEntryAsState()
                Scaffold(bottomBar = {
                    NavigationBar {
                        listOf("Library", "Reader", "Settings").forEach { tab ->
                            NavigationBarItem(
                                selected = current?.destination?.route == tab,
                                icon = { Text(tab) },
                                onClick = {
                                    nav.navigate(tab) {
                                        popUpTo("Library")
                                        launchSingleTop = true
                                    }
                                },
                            )
                        }
                    }
                }) { padding ->
                    NavHost(nav, "Library", Modifier.padding(padding)) {
                        composable("Library") { LibraryScreen(status) }
                        composable("Reader") { ReaderScreen() }
                        composable("Settings") { SettingsScreen(mode) }
                    }
                }
            }
        }
    }
}
