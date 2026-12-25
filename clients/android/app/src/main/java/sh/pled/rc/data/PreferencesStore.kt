package sh.pled.rc.data

import android.content.Context
import android.os.Build
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.floatPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map

private val Context.pledPrefs: DataStore<Preferences> by preferencesDataStore(name = "pled_rc_prefs")

class PreferencesStore(private val context: Context) {

    val deviceName: Flow<String> = context.pledPrefs.data.map { prefs ->
        prefs[KEY_DEVICE_NAME]?.takeIf { it.isNotBlank() } ?: defaultDeviceName()
    }

    val lastActiveHost: Flow<String?> = context.pledPrefs.data.map { prefs ->
        prefs[KEY_LAST_HOST]?.takeIf { it.isNotBlank() }
    }

    val autoConnectLastHost: Flow<Boolean> = context.pledPrefs.data.map { prefs ->
        prefs[KEY_AUTO_CONNECT_LAST_HOST] ?: true
    }

    val themeMode: Flow<String> = context.pledPrefs.data.map { prefs ->
        if (prefs[KEY_THEME_MODE] == "light") "light" else "dark"
    }

    val visualSettings: Flow<AppVisualSettings> = context.pledPrefs.data.map { prefs ->
        AppVisualSettings(
            isDarkTheme = prefs[KEY_THEME_MODE] != "light",
            uiScale = AppVisualSettings.clampUiScale(prefs[KEY_UI_SCALE] ?: AppVisualSettings.DEFAULT_SCALE),
            fontScale = AppVisualSettings.clampFontScale(prefs[KEY_FONT_SCALE] ?: AppVisualSettings.DEFAULT_SCALE),
            codeFontScale = AppVisualSettings.clampCodeFontScale(
                prefs[KEY_CODE_FONT_SCALE] ?: AppVisualSettings.DEFAULT_SCALE,
            ),
            density = UiDensity.fromId(prefs[KEY_UI_DENSITY]),
            showThinkingExpanded = prefs[KEY_SHOW_THINKING_EXPANDED] ?: false,
            wrapCodeLines = prefs[KEY_WRAP_CODE_LINES] ?: false,
        )
    }

    suspend fun setDeviceName(name: String) {
        context.pledPrefs.edit { prefs ->
            prefs[KEY_DEVICE_NAME] = name.trim().ifEmpty { defaultDeviceName() }
        }
    }

    suspend fun setLastActiveHost(hostName: String?) {
        context.pledPrefs.edit { prefs ->
            if (hostName.isNullOrBlank()) {
                prefs.remove(KEY_LAST_HOST)
            } else {
                prefs[KEY_LAST_HOST] = hostName.trim()
            }
        }
    }

    suspend fun setAutoConnectLastHost(enabled: Boolean) {
        context.pledPrefs.edit { prefs ->
            prefs[KEY_AUTO_CONNECT_LAST_HOST] = enabled
        }
    }

    suspend fun setThemeMode(mode: String) {
        context.pledPrefs.edit { prefs ->
            prefs[KEY_THEME_MODE] = if (mode == "light") "light" else "dark"
        }
    }

    suspend fun saveVisualSettings(settings: AppVisualSettings) {
        context.pledPrefs.edit { prefs ->
            prefs[KEY_THEME_MODE] = if (settings.isDarkTheme) "dark" else "light"
            prefs[KEY_UI_SCALE] = AppVisualSettings.clampUiScale(settings.uiScale)
            prefs[KEY_FONT_SCALE] = AppVisualSettings.clampFontScale(settings.fontScale)
            prefs[KEY_CODE_FONT_SCALE] = AppVisualSettings.clampCodeFontScale(settings.codeFontScale)
            prefs[KEY_UI_DENSITY] = settings.density.id
            prefs[KEY_SHOW_THINKING_EXPANDED] = settings.showThinkingExpanded
            prefs[KEY_WRAP_CODE_LINES] = settings.wrapCodeLines
        }
    }

    companion object {
        private val KEY_DEVICE_NAME = stringPreferencesKey("device_name")
        private val KEY_LAST_HOST = stringPreferencesKey("last_active_host")
        private val KEY_AUTO_CONNECT_LAST_HOST = booleanPreferencesKey("auto_connect_last_host")
        private val KEY_THEME_MODE = stringPreferencesKey("theme_mode")
        private val KEY_UI_SCALE = floatPreferencesKey("ui_scale")
        private val KEY_FONT_SCALE = floatPreferencesKey("font_scale")
        private val KEY_CODE_FONT_SCALE = floatPreferencesKey("code_font_scale")
        private val KEY_UI_DENSITY = stringPreferencesKey("ui_density")
        private val KEY_SHOW_THINKING_EXPANDED = booleanPreferencesKey("show_thinking_expanded")
        private val KEY_WRAP_CODE_LINES = booleanPreferencesKey("wrap_code_lines")

        fun defaultDeviceName(): String {
            val model = Build.MODEL?.trim().orEmpty()
            return if (model.isNotEmpty()) model else "Android"
        }
    }
}
