package com.koosuto.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

@Composable
fun KoosutoTheme(mode: String, content: @Composable () -> Unit) {
    val colors = when {
        mode == "amoled" -> darkColorScheme(
            background = Color.Black, surface = Color(0xFF0E0D0C), primary = Color(0xFFD4845A)
        )
        mode == "light" || (mode == "system" && !isSystemInDarkTheme()) -> lightColorScheme(
            background = Color(0xFFF5F0E8), surface = Color(0xFFFBF8F3), primary = Color(0xFFB8633B)
        )
        else -> darkColorScheme(
            background = Color(0xFF141210), surface = Color(0xFF1F1B18), primary = Color(0xFFD4845A)
        )
    }
    MaterialTheme(colorScheme = colors, content = content)
}
