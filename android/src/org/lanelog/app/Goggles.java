package org.lanelog.app;

import android.annotation.SuppressLint;
import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothGatt;
import android.bluetooth.BluetoothGattCallback;
import android.bluetooth.BluetoothGattCharacteristic;
import android.bluetooth.BluetoothGattDescriptor;
import android.bluetooth.BluetoothGattService;
import android.bluetooth.BluetoothManager;
import android.bluetooth.BluetoothProfile;
import android.bluetooth.le.BluetoothLeScanner;
import android.bluetooth.le.ScanCallback;
import android.bluetooth.le.ScanResult;
import android.bluetooth.le.ScanSettings;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.os.Handler;
import android.os.Looper;
import java.util.ArrayDeque;
import java.util.UUID;

/**
 * Carries messages to and from the goggles. What they mean is decided in the Rust core.
 * Everything here runs on the main thread, so no step can overtake another.
 */
@SuppressLint("MissingPermission") // MainActivity asks before calling open()
final class Goggles {
    interface Listener { void ready(); void data(byte[] message); void closed(String why); }

    private static final int MAKER = 0x067D;
    private static final UUID SERVICE = UUID.fromString("00010001-8589-4d81-9803-a7a8ab3b0c06");
    private static final UUID TO = UUID.fromString("00012001-8589-4d81-9803-a7a8ab3b0c06");
    private static final UUID FROM = UUID.fromString("00012000-8589-4d81-9803-a7a8ab3b0c06");
    private static final UUID NOTIFY = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb");
    private static final String NOT_FOUND = "goggles not found. Turn them on, keep them close, and force-stop the FORM app";

    private final Context context;
    private final Listener listener;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final ArrayDeque<byte[]> queue = new ArrayDeque<>();
    private BluetoothGatt gatt;
    private BluetoothDevice device;
    private BluetoothGattCharacteristic to;
    private BluetoothLeScanner scanner;
    private boolean active, ready, writing, closing;
    private int tries;
    private final Runnable late = () -> fail(NOT_FOUND);

    Goggles(Context context, Listener listener) { this.context = context; this.listener = listener; }

    void open() {
        end();
        active = true;
        tries = 0;
        BluetoothManager m = (BluetoothManager) context.getSystemService(Context.BLUETOOTH_SERVICE);
        BluetoothAdapter a = m == null ? null : m.getAdapter();
        if (a == null) { fail("this phone has no Bluetooth"); return; }
        if (!a.isEnabled()) { fail("Bluetooth is turned off"); return; }
        for (BluetoothDevice d : a.getBondedDevices()) {
            // goggles already paired for the FORM app need no new pairing
            if (d.getName() != null && d.getName().startsWith("FORM")) { connect(d); return; }
        }
        scanner = a.getBluetoothLeScanner();
        if (scanner == null) { fail("Bluetooth is turned off"); return; }
        scanner.startScan(null, new ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build(), found);
        main.postDelayed(late, 25_000);
    }

    private final ScanCallback found = new ScanCallback() {
        @Override public void onScanResult(int type, ScanResult r) {
            if (r.getScanRecord() == null || r.getScanRecord().getManufacturerSpecificData(MAKER) == null) return;
            main.post(() -> {
                if (!active || scanner == null) return;
                stopScan();
                pair(r.getDevice());
            });
        }
        @Override public void onScanFailed(int code) { main.post(() -> fail("Android could not search for devices (" + code + ")")); }
    };

    private void stopScan() {
        main.removeCallbacks(late);
        if (scanner != null) try { scanner.stopScan(found); } catch (RuntimeException e) { /* Bluetooth was just turned off */ }
        scanner = null;
    }

    private boolean listening;
    private final BroadcastReceiver bonds = new BroadcastReceiver() {
        @Override @SuppressWarnings("deprecation") public void onReceive(Context c, Intent i) {
            BluetoothDevice d = i.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE);
            if (!active || d == null || !d.equals(device)) return;
            int state = i.getIntExtra(BluetoothDevice.EXTRA_BOND_STATE, 0);
            if (state == BluetoothDevice.BOND_BONDED) { stopListening(); connect(d); }
            else if (state == BluetoothDevice.BOND_NONE) fail("pairing was not completed");
        }
    };
    private void stopListening() { if (listening) context.unregisterReceiver(bonds); listening = false; }

    private void pair(BluetoothDevice d) {
        device = d;
        if (d.getBondState() == BluetoothDevice.BOND_BONDED) { connect(d); return; }
        context.registerReceiver(bonds, new IntentFilter(BluetoothDevice.ACTION_BOND_STATE_CHANGED));
        listening = true;
        // Android shows the code and asks the person to compare it
        if (!d.createBond()) fail("Android could not start pairing");
    }

    private void connect(BluetoothDevice d) {
        device = d;
        main.removeCallbacks(late);
        main.postDelayed(late, 30_000);
        gatt = d.connectGatt(context, false, callback, BluetoothDevice.TRANSPORT_LE);
    }

    private final BluetoothGattCallback callback = new BluetoothGattCallback() {
        private void on(BluetoothGatt g, Runnable r) { main.post(() -> { if (active && g == gatt) r.run(); }); }

        @Override public void onConnectionStateChange(BluetoothGatt g, int status, int state) {
            on(g, () -> {
                if (state == BluetoothProfile.STATE_CONNECTED) { if (!g.requestMtu(512)) g.discoverServices(); return; }
                if (state != BluetoothProfile.STATE_DISCONNECTED) return;
                // the first attempt often fails on Android, so try once more
                if (!ready && tries++ < 2) { g.close(); gatt = null; BluetoothDevice d = device; main.postDelayed(() -> { if (active && gatt == null) connect(d); }, 600); }
                else fail(ready ? "the goggles disconnected" : NOT_FOUND);
            });
        }
        @Override public void onMtuChanged(BluetoothGatt g, int mtu, int status) { on(g, g::discoverServices); }
        @Override @SuppressWarnings("deprecation") public void onServicesDiscovered(BluetoothGatt g, int status) {
            on(g, () -> {
                BluetoothGattService s = g.getService(SERVICE);
                BluetoothGattCharacteristic from = s == null ? null : s.getCharacteristic(FROM);
                to = s == null ? null : s.getCharacteristic(TO);
                BluetoothGattDescriptor n = from == null ? null : from.getDescriptor(NOTIFY);
                if (to == null || n == null) { fail("these goggles speak a different protocol"); return; }
                g.setCharacteristicNotification(from, true);
                n.setValue(BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE);
                if (!g.writeDescriptor(n)) fail("the goggles did not answer");
            });
        }
        @Override public void onDescriptorWrite(BluetoothGatt g, BluetoothGattDescriptor d, int status) {
            on(g, () -> {
                if (status != BluetoothGatt.GATT_SUCCESS) { fail("the goggles refused the connection. Remove them in Android's Bluetooth settings and pair again"); return; }
                main.removeCallbacks(late);
                ready = true;
                listener.ready();
            });
        }
        @Override @SuppressWarnings("deprecation") public void onCharacteristicChanged(BluetoothGatt g, BluetoothGattCharacteristic c) {
            byte[] v = c.getValue().clone(); // Android reuses the buffer
            on(g, () -> { if (FROM.equals(c.getUuid())) listener.data(v); });
        }
        @Override public void onCharacteristicWrite(BluetoothGatt g, BluetoothGattCharacteristic c, int status) {
            on(g, () -> {
                writing = false;
                if (status != BluetoothGatt.GATT_SUCCESS) fail("the goggles refused a request");
                else next();
            });
        }
    };

    void send(byte[] message) { if (active && ready) { queue.add(message); next(); } }

    @SuppressWarnings("deprecation") private void next() {
        if (writing) return;
        byte[] m = queue.poll();
        if (m == null) { if (closing) end(); return; }
        to.setValue(m);
        to.setWriteType(BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT);
        writing = gatt.writeCharacteristic(to);
        if (!writing) fail("the phone could not send a message");
    }

    /** Hangs up once everything waiting has been sent. */
    void close() {
        if (!active) return;
        closing = true;
        if (!writing && queue.isEmpty()) { end(); return; }
        main.postDelayed(() -> { if (closing) end(); }, 2_000);
    }

    private void fail(String why) { if (active) { end(); listener.closed(why); } }

    void end() {
        active = ready = writing = closing = false;
        stopScan();
        stopListening();
        queue.clear();
        if (gatt != null) { gatt.disconnect(); gatt.close(); }
        gatt = null;
    }
}
