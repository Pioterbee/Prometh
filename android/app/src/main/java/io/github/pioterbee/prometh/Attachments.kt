package io.github.pioterbee.prometh

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.net.Uri
import android.provider.OpenableColumns
import android.util.LruCache
import androidx.core.content.FileProvider
import androidx.exifinterface.media.ExifInterface
import io.github.pioterbee.prometh.core.Message
import io.github.pioterbee.prometh.core.PromethCore
import io.github.pioterbee.prometh.core.maxFileSize
import java.io.File

/**
 * Załączniki: przygotowanie do wysłania (US-3.4), otwieranie, zapisywanie, miniatury.
 *
 * Zdjęcia są przed wysłaniem dekodowane i kodowane od nowa do JPEG — to usuwa
 * wszystkie metadane EXIF (lokalizację GPS, model telefonu, datę), a przy okazji
 * zmniejsza bardzo duże zdjęcia do [MAX_PHOTO_PX] na dłuższym boku.
 */
object Attachments {
    const val MAX_PHOTO_PX = 2560
    private const val JPEG_QUALITY = 85
    private const val AUTHORITY_SUFFIX = ".pliki"

    class TooLarge : Exception(tr(R.string.file_too_large))

    data class Prepared(val file: File, val name: String, val mime: String)

    private val photoTypes = setOf("image/jpeg", "image/png", "image/webp", "image/heic", "image/heif")

    /** Kopiuje wybrany plik do katalogu roboczego; zdjęcia — bez EXIF. Wywoływać poza wątkiem UI. */
    fun prepare(context: Context, uri: Uri): Prepared {
        val resolver = context.contentResolver
        var name = "plik"
        var size = -1L
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
            ?.use { c ->
                if (c.moveToFirst()) {
                    c.getString(0)?.let { name = it }
                    if (!c.isNull(1)) size = c.getLong(1)
                }
            }
        val mime = resolver.getType(uri) ?: "application/octet-stream"
        val dir = File(context.cacheDir, "wysylane").apply { mkdirs() }

        if (mime in photoTypes) {
            stripPhoto(context, uri)?.let { bitmap ->
                val jpgName = name.substringBeforeLast('.', name) + ".jpg"
                val out = File.createTempFile("zdjecie", ".jpg", dir)
                out.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, JPEG_QUALITY, it) }
                bitmap.recycle()
                return Prepared(out, jpgName, "image/jpeg")
            }
        }

        if (size > maxFileSize().toLong()) throw TooLarge()
        val out = File.createTempFile("plik", ".bin", dir)
        resolver.openInputStream(uri)!!.use { input ->
            out.outputStream().use { output ->
                val copied = input.copyTo(output)
                if (copied > maxFileSize().toLong()) {
                    out.delete()
                    throw TooLarge()
                }
            }
        }
        return Prepared(out, name, mime)
    }

    /** Dekoduje zdjęcie (z uwzględnieniem obrotu z EXIF), zmniejsza, zwraca bitmapę bez metadanych. */
    private fun stripPhoto(context: Context, uri: Uri): Bitmap? {
        val resolver = context.contentResolver
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        var sample = 1
        while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= MAX_PHOTO_PX) sample *= 2
        val decoded = resolver.openInputStream(uri)?.use {
            BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inSampleSize = sample })
        } ?: return null

        val orientation = resolver.openInputStream(uri)?.use {
            ExifInterface(it).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
        } ?: ExifInterface.ORIENTATION_NORMAL
        val matrix = Matrix()
        when (orientation) {
            ExifInterface.ORIENTATION_ROTATE_90 -> matrix.postRotate(90f)
            ExifInterface.ORIENTATION_ROTATE_180 -> matrix.postRotate(180f)
            ExifInterface.ORIENTATION_ROTATE_270 -> matrix.postRotate(270f)
            ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> matrix.postScale(-1f, 1f)
            ExifInterface.ORIENTATION_FLIP_VERTICAL -> matrix.postScale(1f, -1f)
        }
        val longer = maxOf(decoded.width, decoded.height)
        if (longer > MAX_PHOTO_PX) {
            val s = MAX_PHOTO_PX.toFloat() / longer
            matrix.postScale(s, s)
        }
        if (matrix.isIdentity) return decoded
        val result = Bitmap.createBitmap(decoded, 0, 0, decoded.width, decoded.height, matrix, true)
        if (result !== decoded) decoded.recycle()
        return result
    }

    /** Plik z wiadomości w katalogu podglądu (tworzony raz). Wywoływać poza wątkiem UI. */
    fun exportForViewing(context: Context, core: PromethCore, m: Message): File {
        val att = m.attachment ?: error("Wiadomość bez pliku")
        val dir = File(context.cacheDir, "pliki/${m.id}").apply { mkdirs() }
        val file = File(dir, att.name)
        if (!file.exists() || file.length() != att.size.toLong()) {
            core.exportFile(m.id, file.absolutePath)
        }
        return file
    }

    /** Otwiera plik w aplikacji systemowej (galeria, przeglądarka PDF…). */
    fun open(context: Context, file: File, mime: String): Boolean {
        val uri = FileProvider.getUriForFile(context, context.packageName + AUTHORITY_SUFFIX, file)
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        return try {
            context.startActivity(Intent.createChooser(intent, tr(R.string.open_file)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        } catch (_: ActivityNotFoundException) {
            false
        }
    }

    /** Zapisuje plik pod wskazanym przez użytkownika adresem (Pobrane, karta…). */
    fun saveTo(context: Context, file: File, dest: Uri) {
        context.contentResolver.openOutputStream(dest)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
    }

    private val thumbs = object : LruCache<String, Bitmap>(16 * 1024 * 1024) {
        override fun sizeOf(key: String, value: Bitmap) = value.byteCount
    }

    /** Miniatura zdjęcia z wiadomości (do ok. 640 px). Wywoływać poza wątkiem UI. */
    fun thumbnail(context: Context, core: PromethCore, m: Message): Bitmap? {
        thumbs.get(m.id)?.let { return it }
        val file = runCatching { exportForViewing(context, core, m) }.getOrNull() ?: return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.path, bounds)
        var sample = 1
        while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= 640) sample *= 2
        val bmp = BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = sample })
            ?: return null
        thumbs.put(m.id, bmp)
        return bmp
    }

    /** Usuwa kopie robocze i podglądy (np. po wysłaniu albo przy czyszczeniu danych). */
    fun clearCache(context: Context) {
        File(context.cacheDir, "wysylane").deleteRecursively()
        File(context.cacheDir, "pliki").deleteRecursively()
        Voice.clearCache(context)
        thumbs.evictAll()
    }

    /** Krótki opis załącznika do podglądów i powiadomień. */
    fun label(att: io.github.pioterbee.prometh.core.Attachment): String =
        if (Voice.isAudio(att)) "🎤 " + tr(R.string.voice_message) else "📎 ${att.name}"

    fun formatSize(bytes: Long): String = when {
        bytes >= 1024 * 1024 -> "%.1f MB".format(bytes / 1048576.0)
        bytes >= 1024 -> "${bytes / 1024} KB"
        else -> "$bytes B"
    }
}
