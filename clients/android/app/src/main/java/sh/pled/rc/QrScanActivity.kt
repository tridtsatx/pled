package sh.pled.rc

import android.os.Bundle
import android.view.WindowManager
import com.journeyapps.barcodescanner.CaptureActivity

/**
 * Non-exported ZXing capture activity with `FLAG_SECURE` enabled so pairing QR frames
 * cannot be captured in screenshots or recents thumbnails.
 */
class QrScanActivity : CaptureActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        super.onCreate(savedInstanceState)
    }
}
