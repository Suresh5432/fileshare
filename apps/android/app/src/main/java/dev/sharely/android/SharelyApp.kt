package dev.sharely.android

import android.app.Application

/** A push can start the process without any screen, so what it needs is set up here. */
class SharelyApp : Application() {
    override fun onCreate() {
        super.onCreate()
        Push.initialize(this)
        IncomingFiles.load(this)
    }
}
