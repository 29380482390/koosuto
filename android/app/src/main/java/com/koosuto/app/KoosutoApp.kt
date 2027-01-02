package com.koosuto.app

import android.app.Application
import android.util.Log
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import uniffi.koosuto_uniffi.KoosutoMobileCore

class KoosutoApp : Application(), DefaultLifecycleObserver {
    private val io = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    lateinit var core: Deferred<KoosutoMobileCore>
        private set

    override fun onCreate() {
        super<Application>.onCreate()
        core = io.async { KoosutoMobileCore.open(filesDir.absolutePath) }
        ProcessLifecycleOwner.get().lifecycle.addObserver(this)
    }

    override fun onStop(owner: LifecycleOwner) {
        // Checkpoint the WAL; keep the handle alive for the next foreground session.
        io.launch {
            runCatching { core.await().shutdown() }
                .onFailure { Log.e("Koosuto", "Checkpoint failed", it) }
        }
    }
}
