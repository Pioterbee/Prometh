package io.github.pioterbee.prometh

import android.os.Build

/**
 * `Reference.reachabilityFence` działająca także na Androidzie 8 (API 26–27).
 *
 * Wiązania UniFFI wywołują ją, żeby GC nie zwolnił obiektu, którego uchwyt
 * właśnie wędruje do rdzenia. Na starszych systemach tę samą gwarancję daje
 * zapis do pola `@Volatile` — kompilator nie może go pominąć, więc obiekt
 * pozostaje osiągalny co najmniej do tego miejsca.
 */
object ReachabilityCompat {
    @Volatile
    private var sink: Any? = null

    @JvmStatic
    fun fence(ref: Any?) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            java.lang.ref.Reference.reachabilityFence(ref)
        } else {
            sink = ref
            sink = null
        }
    }
}
