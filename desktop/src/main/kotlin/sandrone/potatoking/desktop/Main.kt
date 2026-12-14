package sandrone.potatoking.desktop

import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import java.awt.Dimension
import sandrone.potatoking.shared.PotatoKingApp
import sandrone.potatoking.shared.createEngineClient

fun main() = application {
    val client = remember { createEngineClient() }
    Window(
        title = "PotatoKing",
        icon = painterResource("potatoking-icon.png"),
        onCloseRequest = {
            client.close()
            exitApplication()
        },
        state = rememberWindowState(width = 1400.dp, height = 900.dp),
    ) {
        LaunchedEffect(Unit) {
            window.minimumSize = Dimension(400, 620)
        }
        PotatoKingApp(client)
    }
}
