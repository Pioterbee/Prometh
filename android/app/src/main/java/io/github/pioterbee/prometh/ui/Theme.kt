package io.github.pioterbee.prometh.ui

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext

private val Ember = Color(0xFFF26B21)
private val Flame = Color(0xFFFFC145)
private val Ash = Color(0xFF2B1B17)

private val LightColors = lightColorScheme(
    primary = Color(0xFFB4470F),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFFFDBCB),
    onPrimaryContainer = Color(0xFF3A1000),
    secondary = Color(0xFF7A5900),
    secondaryContainer = Flame,
    background = Color(0xFFFFFBF8),
    surface = Color(0xFFFFFBF8),
)

private val DarkColors = darkColorScheme(
    primary = Color(0xFFFFB693),
    onPrimary = Color(0xFF5C1A00),
    primaryContainer = Color(0xFF833300),
    onPrimaryContainer = Color(0xFFFFDBCB),
    secondary = Flame,
    background = Ash,
    surface = Ash,
)

@Composable
fun PromethTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val context = LocalContext.current
    val colors = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        dark -> DarkColors
        else -> LightColors
    }
    MaterialTheme(colorScheme = colors, content = content)
}

/** Kolor akcentu marki (np. ikona płomienia). */
val PromethEmber = Ember
