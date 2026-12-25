package sh.pled.rc

import android.app.Application
import sh.pled.rc.data.StartupCache

class PledRcApp : Application() {
    override fun onCreate() {
        super.onCreate()
        StartupCache.prewarm(this)
    }
}
