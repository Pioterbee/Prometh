package io.github.pioterbee.prometh

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothServerSocket
import android.bluetooth.BluetoothSocket
import android.bluetooth.le.AdvertiseCallback
import android.bluetooth.le.AdvertiseData
import android.bluetooth.le.AdvertiseSettings
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.content.pm.PackageManager
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelUuid
import androidx.core.content.ContextCompat
import io.github.pioterbee.prometh.core.LinkIo
import io.github.pioterbee.prometh.core.LinkMode
import io.github.pioterbee.prometh.core.LocalLink
import io.github.pioterbee.prometh.core.Network
import io.github.pioterbee.prometh.core.PromethCore
import io.github.pioterbee.prometh.core.Route
import java.io.InputStream
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit

/**
 * Łączność w pobliżu bez internetu (US-5.1, US-5.2, US-2.5): Bluetooth LE
 * i wspólna sieć Wi-Fi (także hotspot bez internetu). Wyłącznie systemowe
 * API Androida — bez Usług Google Play (TS-8).
 *
 * - Telefon ogłasza krótkie, zmieniające się co 15 min oznaczenie, które
 *   rozpoznają tylko jego kontakty (rdzeń: `nearbyToken` / `matchNearbyToken`).
 * - Po rozpoznaniu kontaktu otwiera gniazdo (Bluetooth L2CAP albo TCP)
 *   i przekazuje je rdzeniowi — przez nie idą te same zaszyfrowane ramki co przez Tor.
 * - Działa, gdy aplikacja jest na ekranie (US-5.1).
 */
object LocalTransport {
    /** Identyfikator usługi Prometh w ogłoszeniach Bluetooth LE. */
    private val SERVICE_UUID: UUID = UUID.fromString("6f2a7c3e-0b1d-4e59-9a1c-5d3b2f8e7a10")
    private const val NSD_TYPE = "_prometh._tcp."
    private const val FLAG_VISIBLE = 0x01
    private const val RETRY_MS = 20_000L
    private const val TICK_MS = 5_000L
    private const val STALE_MS = 90_000L
    private const val TOKEN_REFRESH_MS = 60_000L

    /** Telefon zauważony w pobliżu (Bluetooth albo Wi-Fi). */
    private data class Candidate(
        val key: String,
        val route: Route,
        val token: ByteArray,
        val visible: Boolean,
        val seenAt: Long,
        val device: BluetoothDevice? = null,
        val psm: Int = 0,
        val host: String? = null,
        val port: Int = 0,
    )

    private lateinit var appContext: Context
    private val main = Handler(Looper.getMainLooper())
    private var worker: ScheduledExecutorService? = null
    private val io = Executors.newCachedThreadPool { r -> Thread(r, "prometh-lokalne").apply { isDaemon = true } }

    private val candidates = ConcurrentHashMap<String, Candidate>()
    private val lastAttempt = ConcurrentHashMap<String, Long>()
    private val openSockets = ConcurrentHashMap.newKeySet<java.io.Closeable>()

    @Volatile private var running = false
    @Volatile private var visible = false
    @Volatile var linked: Set<Long> = emptySet()

    /** Wizytówki osób w pobliżu (US-2.5) — wywoływane z wątku sieci. */
    @Volatile var onCard: ((String) -> Unit)? = null

    // Bluetooth
    private var l2capServer: BluetoothServerSocket? = null
    private var advertising: AdvertiseCallback? = null
    private var scanning: ScanCallback? = null
    private var advertisedToken: ByteArray? = null
    private var advertisedVisible = false

    // Wi-Fi
    private var tcpServer: ServerSocket? = null
    private var nsdRegistration: NsdManager.RegistrationListener? = null
    private var nsdDiscovery: NsdManager.DiscoveryListener? = null
    private var myServiceName: String? = null
    private var nsdToken: ByteArray? = null
    private var nsdVisible = false
    private val resolveQueue = java.util.concurrent.LinkedBlockingQueue<NsdServiceInfo>()
    @Volatile private var resolving = false

    // ------------------------------------------------------------------
    // Stan i uprawnienia
    // ------------------------------------------------------------------

    enum class BluetoothState { READY, NEEDS_PERMISSION, OFF, UNSUPPORTED }

    /** Bluetooth L2CAP wymaga Androida 10. */
    fun bluetoothSupported(context: Context): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q &&
            context.packageManager.hasSystemFeature(PackageManager.FEATURE_BLUETOOTH_LE)

    fun bluetoothPermissions(): Array<String> =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            arrayOf(
                Manifest.permission.BLUETOOTH_SCAN,
                Manifest.permission.BLUETOOTH_ADVERTISE,
                Manifest.permission.BLUETOOTH_CONNECT,
            )
        } else {
            arrayOf(Manifest.permission.ACCESS_FINE_LOCATION)
        }

    fun hasBluetoothPermissions(context: Context): Boolean = bluetoothPermissions().all {
        ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED
    }

    fun bluetoothState(context: Context): BluetoothState {
        if (!bluetoothSupported(context)) return BluetoothState.UNSUPPORTED
        if (!hasBluetoothPermissions(context)) return BluetoothState.NEEDS_PERMISSION
        val adapter = adapter(context) ?: return BluetoothState.UNSUPPORTED
        return if (adapter.isEnabled) BluetoothState.READY else BluetoothState.OFF
    }

    private fun adapter(context: Context): BluetoothAdapter? =
        context.getSystemService(BluetoothManager::class.java)?.adapter

    private val core: PromethCore? get() = PromethApp.instance.core
    private val network: Network? get() = PromethApp.instance.network

    // ------------------------------------------------------------------
    // Uruchamianie
    // ------------------------------------------------------------------

    /** Włącza łączność w pobliżu (aplikacja na ekranie, opcja włączona). */
    @Synchronized
    fun start(context: Context) {
        appContext = context.applicationContext
        if (running || !Prefs.nearbyEnabled(appContext)) return
        if (core == null || network == null) return
        running = true
        CrashLog.step(appContext, "łączność w pobliżu (Wi-Fi, Bluetooth)")
        val w = Executors.newSingleThreadScheduledExecutor { r -> Thread(r, "prometh-pobliskie").apply { isDaemon = true } }
        worker = w
        w.execute {
            runCatching { startWifi() }
            runCatching { startBluetooth() }
        }
        w.scheduleWithFixedDelay({ runCatching { tick() } }, TICK_MS, TICK_MS, TimeUnit.MILLISECONDS)
        w.scheduleWithFixedDelay({ runCatching { refreshAnnouncements() } }, TOKEN_REFRESH_MS, TOKEN_REFRESH_MS, TimeUnit.MILLISECONDS)
    }

    /** Wyłącza łączność w pobliżu i zamyka łącza. */
    @Synchronized
    fun stop() {
        if (!running) return
        running = false
        val w = worker
        worker = null
        w?.execute {
            runCatching { stopBluetooth() }
            runCatching { stopWifi() }
            openSockets.forEach { runCatching { it.close() } }
            openSockets.clear()
            candidates.clear()
        }
        w?.shutdown()
    }

    /** Uruchamia ponownie (np. po nadaniu zgody na Bluetooth albo zmianie ustawienia). */
    fun restart(context: Context) {
        stop()
        main.postDelayed({ start(context) }, 500)
    }

    /** Widoczność dla osób w pobliżu (US-2.5) — ekran „Dodaj osobę w pobliżu”. */
    fun setVisible(on: Boolean) {
        visible = on
        worker?.execute { runCatching { refreshAnnouncements() } }
    }

    // ------------------------------------------------------------------
    // Decyzje: z kim się łączyć
    // ------------------------------------------------------------------

    private fun tick() {
        val now = System.currentTimeMillis()
        candidates.values.removeAll { now - it.seenAt > STALE_MS }
        for (c in candidates.values) consider(c, now)
    }

    private fun consider(c: Candidate, now: Long) {
        if (!running) return
        val core = core ?: return
        val attempt = lastAttempt[c.key] ?: 0L
        if (now - attempt < RETRY_MS) return
        val contact = runCatching { core.matchNearbyToken(c.token, now) }.getOrNull()
        if (contact == null) {
            // Nieznany telefon: wymiana wizytówek, jeśli oboje jesteśmy widoczni (US-2.5).
            if (visible && c.visible) {
                lastAttempt[c.key] = now
                connect(c, LinkMode.CARD)
            }
            return
        }
        if (contact in linked) return
        // Ten sam kontakt przez Wi-Fi i Bluetooth — wystarczy jedno łącze (Wi-Fi szybsze).
        if (c.route == Route.BLUETOOTH && candidates.values.any {
                it.route == Route.WIFI && runCatching { core.matchNearbyToken(it.token, now) }.getOrNull() == contact
            }
        ) return
        lastAttempt[c.key] = now
        connect(c, LinkMode.CONTACT)
    }

    private fun connect(c: Candidate, mode: LinkMode) {
        io.execute {
            runCatching {
                when (c.route) {
                    Route.WIFI -> {
                        val s = Socket()
                        s.connect(InetSocketAddress(c.host, c.port), 5_000)
                        s.tcpNoDelay = true
                        attach(s, s.getInputStream(), s.getOutputStream(), Route.WIFI, mode)
                    }
                    Route.BLUETOOTH -> {
                        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return@runCatching
                        val s = connectL2cap(c.device ?: return@runCatching, c.psm)
                        attach(s, s.inputStream, s.outputStream, Route.BLUETOOTH, mode)
                    }
                    else -> Unit // Tor i skrzynka nie są łączami lokalnymi
                }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun connectL2cap(device: BluetoothDevice, psm: Int): BluetoothSocket {
        val s = device.createInsecureL2capChannel(psm)
        s.connect()
        return s
    }

    /** Gniazdo → rdzeń: czytanie w osobnym wątku, zapis z wątku sieci. */
    private fun attach(
        socket: java.io.Closeable,
        input: InputStream,
        output: OutputStream,
        route: Route,
        mode: LinkMode,
    ) {
        val net = network ?: run { socket.close(); return }
        openSockets.add(socket)
        val bridge = SocketLink(socket, output)
        val link = net.openLink(route, mode, bridge)
        io.execute {
            val buf = ByteArray(16 * 1024)
            try {
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    if (n > 0) link.received(buf.copyOf(n))
                }
            } catch (_: Exception) {
                // Rozłączenie albo oddalenie się telefonu.
            } finally {
                link.closed()
                runCatching { socket.close() }
                openSockets.remove(socket)
                link.close()
            }
        }
    }

    private class SocketLink(val socket: java.io.Closeable, val output: OutputStream) : LinkIo {
        override fun write(data: ByteArray): Boolean = try {
            output.write(data)
            output.flush()
            true
        } catch (_: Exception) {
            false
        }

        override fun shutdown() {
            runCatching { socket.close() }
        }

        override fun onCard(card: String) {
            LocalTransport.onCard?.invoke(card)
        }
    }

    private fun acceptLoop(name: String, accept: () -> Pair<java.io.Closeable, Pair<InputStream, OutputStream>>?, route: Route) {
        io.execute {
            Thread.currentThread().name = name
            while (running) {
                val got = runCatching { accept() }.getOrNull() ?: break
                val (socket, streams) = got
                if (socket is Socket) socket.tcpNoDelay = true
                attach(socket, streams.first, streams.second, route, LinkMode.ACCEPT)
            }
        }
    }

    // ------------------------------------------------------------------
    // Ogłoszenia
    // ------------------------------------------------------------------

    private fun currentToken(): ByteArray? =
        runCatching { core?.nearbyToken(System.currentTimeMillis()) }.getOrNull()

    private fun refreshAnnouncements() {
        if (!running) return
        val token = currentToken() ?: return
        if (l2capServer != null && (!token.contentEquals(advertisedToken) || visible != advertisedVisible)) {
            runCatching { restartAdvertising() }
        }
        if (tcpServer != null && (!token.contentEquals(nsdToken) || visible != nsdVisible)) {
            runCatching { registerNsd() }
        }
    }

    private fun hex(b: ByteArray): String = b.joinToString("") { "%02x".format(it) }

    private fun unhex(s: String): ByteArray? = runCatching {
        ByteArray(s.length / 2) { i -> s.substring(2 * i, 2 * i + 2).toInt(16).toByte() }
    }.getOrNull()

    // ------------------------------------------------------------------
    // Wi-Fi: wspólna sieć albo hotspot, wykrywanie przez mDNS (NSD)
    // ------------------------------------------------------------------

    private fun nsd(): NsdManager? = appContext.getSystemService(NsdManager::class.java)

    private fun startWifi() {
        val server = ServerSocket(0)
        tcpServer = server
        acceptLoop("prometh-tcp", {
            val s = server.accept()
            s to (s.getInputStream() to s.getOutputStream())
        }, Route.WIFI)
        registerNsd()
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) {}
            override fun onDiscoveryStopped(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onServiceFound(info: NsdServiceInfo) {
                if (info.serviceName == myServiceName) return
                resolveQueue.offer(info)
                resolveNext()
            }
            override fun onServiceLost(info: NsdServiceInfo) {
                candidates.remove("wifi:" + info.serviceName)
            }
        }
        nsdDiscovery = listener
        nsd()?.discoverServices(NSD_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
    }

    private fun registerNsd() {
        val manager = nsd() ?: return
        val server = tcpServer ?: return
        val token = currentToken() ?: return
        nsdRegistration?.let { runCatching { manager.unregisterService(it) } }
        val info = NsdServiceInfo().apply {
            serviceName = myServiceName ?: ("prometh-" + UUID.randomUUID().toString().take(8))
            serviceType = NSD_TYPE
            port = server.localPort
            setAttribute("t", hex(token))
            setAttribute("v", if (visible) "1" else "0")
        }
        val listener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(info: NsdServiceInfo) {
                myServiceName = info.serviceName
            }
            override fun onRegistrationFailed(info: NsdServiceInfo, errorCode: Int) {}
            override fun onServiceUnregistered(info: NsdServiceInfo) {}
            override fun onUnregistrationFailed(info: NsdServiceInfo, errorCode: Int) {}
        }
        nsdRegistration = listener
        myServiceName = info.serviceName
        manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
        nsdToken = token
        nsdVisible = visible
    }

    /** NSD rozwiązuje adresy po jednym naraz. */
    @Suppress("DEPRECATION", "NewApi")
    private fun resolveNext() {
        synchronized(this) {
            if (resolving) return
            val next = resolveQueue.poll() ?: return
            resolving = true
            nsd()?.resolveService(next, object : NsdManager.ResolveListener {
                override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) {
                    synchronized(this@LocalTransport) { resolving = false }
                    resolveNext()
                }
                override fun onServiceResolved(info: NsdServiceInfo) {
                    synchronized(this@LocalTransport) { resolving = false }
                    val attrs = info.attributes
                    val token = attrs["t"]?.let { unhex(String(it)) }
                    val host = info.host?.hostAddress
                    if (token != null && host != null) {
                        val c = Candidate(
                            key = "wifi:" + info.serviceName,
                            route = Route.WIFI,
                            token = token,
                            visible = attrs["v"]?.let { String(it) } == "1",
                            seenAt = System.currentTimeMillis(),
                            host = host,
                            port = info.port,
                        )
                        candidates[c.key] = c
                        worker?.execute { runCatching { consider(c, System.currentTimeMillis()) } }
                    }
                    resolveNext()
                }
            }) ?: run { resolving = false }
        }
    }

    private fun stopWifi() {
        val manager = nsd()
        nsdDiscovery?.let { runCatching { manager?.stopServiceDiscovery(it) } }
        nsdRegistration?.let { runCatching { manager?.unregisterService(it) } }
        nsdDiscovery = null
        nsdRegistration = null
        nsdToken = null
        runCatching { tcpServer?.close() }
        tcpServer = null
        resolveQueue.clear()
        resolving = false
    }

    // ------------------------------------------------------------------
    // Bluetooth LE: ogłoszenie z oznaczeniem i numerem kanału L2CAP
    // ------------------------------------------------------------------

    @SuppressLint("MissingPermission")
    private fun startBluetooth() {
        if (bluetoothState(appContext) != BluetoothState.READY) return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
        val adapter = adapter(appContext) ?: return
        val server = adapter.listenUsingInsecureL2capChannel()
        l2capServer = server
        acceptLoop("prometh-l2cap", {
            val s = server.accept()
            s to (s.inputStream to s.outputStream)
        }, Route.BLUETOOTH)
        restartAdvertising()

        val scanner = adapter.bluetoothLeScanner ?: return
        val callback = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) = onBle(result)
            override fun onBatchScanResults(results: MutableList<ScanResult>) = results.forEach { onBle(it) }
        }
        scanning = callback
        val filter = ScanFilter.Builder().setServiceData(ParcelUuid(SERVICE_UUID), ByteArray(0)).build()
        val settings = ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_BALANCED).build()
        scanner.startScan(listOf(filter), settings, callback)
    }

    private fun onBle(result: ScanResult) {
        val data = result.scanRecord?.getServiceData(ParcelUuid(SERVICE_UUID)) ?: return
        if (data.size < 10) return
        val c = Candidate(
            key = "bt:" + result.device.address,
            route = Route.BLUETOOTH,
            token = data.copyOfRange(1, 9),
            visible = (data[0].toInt() and FLAG_VISIBLE) != 0,
            seenAt = System.currentTimeMillis(),
            device = result.device,
            psm = data[9].toInt() and 0xff,
        )
        val known = candidates.put(c.key, c)
        if (known == null || !known.token.contentEquals(c.token) || known.visible != c.visible) {
            worker?.execute { runCatching { consider(c, System.currentTimeMillis()) } }
        }
    }

    @SuppressLint("MissingPermission")
    private fun restartAdvertising() {
        val adapter = adapter(appContext) ?: return
        val advertiser = adapter.bluetoothLeAdvertiser ?: return
        val server = l2capServer ?: return
        val token = currentToken() ?: return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
        advertising?.let { runCatching { advertiser.stopAdvertising(it) } }
        // Flagi | oznaczenie [8] | kanał L2CAP [1] — mieści się w 31 bajtach ogłoszenia.
        val payload = ByteArray(10)
        payload[0] = (if (visible) FLAG_VISIBLE else 0).toByte()
        token.copyInto(payload, 1, 0, 8)
        payload[9] = (server.psm and 0xff).toByte()
        val settings = AdvertiseSettings.Builder()
            .setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_BALANCED)
            .setTxPowerLevel(AdvertiseSettings.ADVERTISE_TX_POWER_MEDIUM)
            .setConnectable(true)
            .build()
        val data = AdvertiseData.Builder()
            .setIncludeDeviceName(false)
            .setIncludeTxPowerLevel(false)
            .addServiceData(ParcelUuid(SERVICE_UUID), payload)
            .build()
        val callback = object : AdvertiseCallback() {}
        advertising = callback
        advertiser.startAdvertising(settings, data, callback)
        advertisedToken = token
        advertisedVisible = visible
    }

    @SuppressLint("MissingPermission")
    private fun stopBluetooth() {
        val adapter = adapter(appContext)
        if (adapter != null && hasBluetoothPermissions(appContext)) {
            advertising?.let { cb -> runCatching { adapter.bluetoothLeAdvertiser?.stopAdvertising(cb) } }
            scanning?.let { cb -> runCatching { adapter.bluetoothLeScanner?.stopScan(cb) } }
        }
        advertising = null
        scanning = null
        advertisedToken = null
        runCatching { l2capServer?.close() }
        l2capServer = null
    }
}
