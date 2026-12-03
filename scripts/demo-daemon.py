#!/usr/bin/env python3
"""Faux daemon EasyPeasyEffects pour les captures d'écran du README.

Sert un état de démonstration et des niveaux animés sur le même protocole
que le vrai daemon (une ligne JSON par message). Aucun accès à PipeWire ni
au micro.

    XDG_RUNTIME_DIR=/tmp/epe-demo python3 scripts/demo-daemon.py &
    XDG_RUNTIME_DIR=/tmp/epe-demo easypeasyeffects gui --no-spawn
"""
import json, math, os, socket, threading, time

def band(kind, freq, gain=0.0, q=0.71):
    return {"kind": kind, "freq": freq, "gain_db": gain, "q": q}

EFFECTS = [
    {"id": "denoise1", "enabled": True, "type": "denoise", "mix": 1.0, "vad_threshold": 0.0},
    {"id": "gate1", "enabled": False, "type": "gate", "threshold_db": -45.0, "range_db": -30.0,
     "attack_ms": 2.0, "hold_ms": 150.0, "release_ms": 120.0},
    {"id": "eq1", "enabled": True, "type": "equalizer", "bands": [
        band("low_cut", 80.0), band("low_shelf", 200.0, 1.5), band("peak", 1000.0, -2.0, 1.0),
        band("peak", 4000.0, 3.0, 1.0), band("high_shelf", 8000.0, 2.0)]},
    {"id": "comp1", "enabled": True, "type": "compressor", "threshold_db": -20.0, "ratio": 3.0,
     "knee_db": 6.0, "attack_ms": 10.0, "release_ms": 120.0, "makeup_db": 3.0},
    {"id": "autogain1", "enabled": False, "type": "auto_gain", "target_db": -20.0, "max_gain_db": 18.0,
     "speed_s": 2.0, "silence_db": -50.0},
    {"id": "limiter1", "enabled": True, "type": "limiter", "ceiling_db": -1.0, "release_ms": 60.0},
]

STATE = {
    "config": {
        "name": "Microphone (EasyPeasyEffects)",
        "input": None,
        "target": None,
        "bypass": False,
        "input_gain_db": 0.0,
        "output_gain_db": 0.0,
        "preset": "Clean voice",
        "effect": EFFECTS,
    },
    "devices": [
        {"name": "alsa_input.usb-mic", "description": "USB Microphone", "capture": True, "virtual_": False},
        {"name": "alsa_input.webcam", "description": "Webcam Microphone", "capture": True, "virtual_": False},
        {"name": "alsa_output.analog", "description": "Built-in Headphones", "capture": False, "virtual_": False},
        {"name": "veemeeter.vi3", "description": "VeeMeeter · Voice chat", "capture": False, "virtual_": True},
    ],
    "presets": [{"name": n, "builtin": True} for n in ("Clean voice", "Broadcast", "Light", "Flat")]
               + [{"name": "Late-night stream", "builtin": False}],
    "input_resolved": "alsa_input.usb-mic",
    "input_online": True,
    "target_online": True,
    "source_name": "easypeasyeffects.mic",
    "running": True,
    "latency_ms": 10.7,
    "pipewire_version": "1.6.11",
}

def serve(conn):
    f = conn.makefile("r")
    def send(msg):
        conn.sendall((json.dumps(msg) + "\n").encode())
    try:
        f.readline()  # subscribe
        send({"msg": "state", "state": STATE})
        t0 = time.time()
        while True:
            t = time.time() - t0
            voice = 0.5 + 0.5 * math.sin(2.3 * t)
            levels = {
                "input": 0.30 + 0.20 * voice,
                "output": 0.45 + 0.25 * voice,
                "effects": [["denoise1", 0.55 + 0.4 * voice], ["gate1", 0.0], ["eq1", 0.0],
                            ["comp1", 2.0 + 4.0 * voice], ["autogain1", 0.0], ["limiter1", 0.4 * voice]],
            }
            send({"msg": "levels", "levels": levels})
            time.sleep(1 / 30)
    except OSError:
        pass

def main():
    path = os.path.join(os.environ["XDG_RUNTIME_DIR"], "easypeasyeffects.sock")
    try:
        os.unlink(path)
    except FileNotFoundError:
        pass
    srv = socket.socket(socket.AF_UNIX)
    srv.bind(path)
    srv.listen()
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=serve, args=(conn,), daemon=True).start()

if __name__ == "__main__":
    main()
