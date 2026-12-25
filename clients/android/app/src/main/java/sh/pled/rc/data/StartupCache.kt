package sh.pled.rc.data

import android.content.Context
import android.content.SharedPreferences

/**
 * Synchronous, non-secret startup cache backed by [SharedPreferences].
 * Prewarmed in [sh.pled.rc.PledRcApp.onCreate] so Frame 1 renders cached hosts,
 * sessions, and visual settings immediately with zero empty-state flicker.
 */
class StartupCache(context: Context) {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    data class Snapshot(
        val visualSettings: AppVisualSettings,
        val hasVisualSettings: Boolean,
        val autoConnectLastHost: Boolean,
        val hasAutoConnectPref: Boolean,
        val deviceName: String?,
        val lastActiveHost: String?,
        val hosts: List<HostUiState>,
        val hasHostsCache: Boolean,
        val sessionsForLastHost: List<SessionUiState>,
    )

    fun loadSnapshot(): Snapshot {
        val hasVisual = prefs.getBoolean(KEY_HAS_VISUAL_SETTINGS, false)
        val visual = if (hasVisual) {
            AppVisualSettings(
                isDarkTheme = prefs.getBoolean(KEY_IS_DARK_THEME, true),
                uiScale = AppVisualSettings.clampUiScale(
                    prefs.getFloat(KEY_UI_SCALE, AppVisualSettings.DEFAULT_SCALE),
                ),
                fontScale = AppVisualSettings.clampFontScale(
                    prefs.getFloat(KEY_FONT_SCALE, AppVisualSettings.DEFAULT_SCALE),
                ),
                codeFontScale = AppVisualSettings.clampCodeFontScale(
                    prefs.getFloat(KEY_CODE_FONT_SCALE, AppVisualSettings.DEFAULT_SCALE),
                ),
                density = UiDensity.fromId(prefs.getString(KEY_UI_DENSITY, null)),
                showThinkingExpanded = prefs.getBoolean(KEY_SHOW_THINKING_EXPANDED, false),
                wrapCodeLines = prefs.getBoolean(KEY_WRAP_CODE_LINES, false),
            )
        } else {
            AppVisualSettings()
        }
        val hasAutoConnectPref = prefs.getBoolean(KEY_HAS_AUTO_CONNECT, false)
        val autoConnectLastHost = if (hasAutoConnectPref) {
            prefs.getBoolean(KEY_AUTO_CONNECT_LAST_HOST, true)
        } else {
            true
        }
        val deviceName = prefs.getString(KEY_DEVICE_NAME, null)?.takeIf { it.isNotBlank() }
        val lastHost = prefs.getString(KEY_LAST_HOST, null)?.takeIf { it.isNotBlank() }
        val hasHosts = prefs.getBoolean(KEY_HAS_HOSTS_CACHE, false)
        val hosts = if (hasHosts) {
            StartupCacheCodec.decodeHosts(prefs.getString(KEY_HOSTS, null))
        } else {
            emptyList()
        }
        val sessions = if (lastHost != null) loadSessions(lastHost) else emptyList()
        return Snapshot(
            visualSettings = visual,
            hasVisualSettings = hasVisual,
            autoConnectLastHost = autoConnectLastHost,
            hasAutoConnectPref = hasAutoConnectPref,
            deviceName = deviceName,
            lastActiveHost = lastHost,
            hosts = hosts,
            hasHostsCache = hasHosts,
            sessionsForLastHost = sessions,
        )
    }

    fun loadSessions(hostName: String): List<SessionUiState> =
        StartupCacheCodec.decodeSessions(prefs.getString(sessionsKey(hostName), null))

    fun saveHosts(hosts: List<HostUiState>) {
        prefs.edit()
            .putString(KEY_HOSTS, StartupCacheCodec.encodeHosts(hosts))
            .putBoolean(KEY_HAS_HOSTS_CACHE, true)
            .apply()
    }

    fun saveSessions(hostName: String, sessions: List<SessionUiState>) {
        prefs.edit()
            .putString(sessionsKey(hostName), StartupCacheCodec.encodeSessions(sessions))
            .apply()
    }

    fun clearSessions(hostName: String) {
        prefs.edit()
            .remove(sessionsKey(hostName))
            .apply()
    }

    fun saveVisualSettings(settings: AppVisualSettings) {
        prefs.edit()
            .putBoolean(KEY_HAS_VISUAL_SETTINGS, true)
            .putBoolean(KEY_IS_DARK_THEME, settings.isDarkTheme)
            .putFloat(KEY_UI_SCALE, AppVisualSettings.clampUiScale(settings.uiScale))
            .putFloat(KEY_FONT_SCALE, AppVisualSettings.clampFontScale(settings.fontScale))
            .putFloat(KEY_CODE_FONT_SCALE, AppVisualSettings.clampCodeFontScale(settings.codeFontScale))
            .putString(KEY_UI_DENSITY, settings.density.id)
            .putBoolean(KEY_SHOW_THINKING_EXPANDED, settings.showThinkingExpanded)
            .putBoolean(KEY_WRAP_CODE_LINES, settings.wrapCodeLines)
            .apply()
    }

    fun saveDeviceName(name: String) {
        val trimmed = name.trim()
        val editor = prefs.edit()
        if (trimmed.isEmpty()) {
            editor.remove(KEY_DEVICE_NAME)
        } else {
            editor.putString(KEY_DEVICE_NAME, trimmed)
        }
        editor.apply()
    }

    fun saveLastActiveHost(hostName: String?) {
        val editor = prefs.edit()
        if (hostName.isNullOrBlank()) {
            editor.remove(KEY_LAST_HOST)
        } else {
            editor.putString(KEY_LAST_HOST, hostName.trim())
        }
        editor.apply()
    }

    fun saveAutoConnectLastHost(enabled: Boolean) {
        prefs.edit()
            .putBoolean(KEY_HAS_AUTO_CONNECT, true)
            .putBoolean(KEY_AUTO_CONNECT_LAST_HOST, enabled)
            .apply()
    }

    private fun sessionsKey(hostName: String): String = "sessions_$hostName"

    companion object {
        private const val PREFS_NAME = "pled_rc_fast_cache"
        private const val KEY_HAS_VISUAL_SETTINGS = "has_visual_settings"
        private const val KEY_IS_DARK_THEME = "is_dark_theme"
        private const val KEY_UI_SCALE = "ui_scale"
        private const val KEY_FONT_SCALE = "font_scale"
        private const val KEY_CODE_FONT_SCALE = "code_font_scale"
        private const val KEY_UI_DENSITY = "ui_density"
        private const val KEY_SHOW_THINKING_EXPANDED = "show_thinking_expanded"
        private const val KEY_WRAP_CODE_LINES = "wrap_code_lines"
        private const val KEY_DEVICE_NAME = "device_name"
        private const val KEY_LAST_HOST = "last_active_host"
        private const val KEY_HAS_AUTO_CONNECT = "has_auto_connect_pref"
        private const val KEY_AUTO_CONNECT_LAST_HOST = "auto_connect_last_host"
        private const val KEY_HAS_HOSTS_CACHE = "has_hosts_cache"
        private const val KEY_HOSTS = "hosts"

        fun prewarm(context: Context) {
            context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        }
    }
}
