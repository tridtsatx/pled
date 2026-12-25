package sh.pled.rc

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.core.view.WindowCompat
import sh.pled.rc.data.AppDestination
import sh.pled.rc.data.RcViewModel
import sh.pled.rc.service.AppForegroundTracker
import sh.pled.rc.ui.PledRcAppScreen
import sh.pled.rc.ui.theme.PledTheme

class MainActivity : ComponentActivity() {

    private val viewModel: RcViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        if (intent?.action == Intent.ACTION_VIEW && !intent.dataString.isNullOrBlank()) {
            handleDeepLinkIntent(intent)
        }

        setContent {
            val state by viewModel.uiState.collectAsState()
            val secureScreen = state.destination is AppDestination.Pair
            LaunchedEffect(secureScreen) {
                if (secureScreen) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
                }
            }
            LaunchedEffect(state.isDarkTheme) {
                val controller = WindowCompat.getInsetsController(window, window.decorView)
                controller.isAppearanceLightStatusBars = !state.isDarkTheme
                controller.isAppearanceLightNavigationBars = !state.isDarkTheme
            }

            PledTheme(visualSettings = state.visualSettings) {
                PledRcAppScreen(
                    state = state,
                    viewModel = viewModel,
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleDeepLinkIntent(intent)
    }

    override fun onStart() {
        super.onStart()
        AppForegroundTracker.setForeground(true)
        viewModel.onAppForeground()
    }

    override fun onStop() {
        super.onStop()
        AppForegroundTracker.setForeground(false)
    }

    private fun handleDeepLinkIntent(intent: Intent?) {
        if (intent?.action == Intent.ACTION_VIEW) {
            val data = intent.dataString
            if (!data.isNullOrBlank()) {
                // Only pre-fills the pairing confirmation sheet — never auto-pairs.
                viewModel.onDeepLink(data)
            }
        }
    }
}
