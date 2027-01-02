package com.koosuto.app.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

@Composable
fun LibraryScreen(status: String) {
    Column(Modifier.padding(24.dp)) {
        Text("Library", style = MaterialTheme.typography.headlineMedium)
        Text(status, color = MaterialTheme.colorScheme.primary)
    }
}
