import ctypes, sys, wave
lib = ctypes.CDLL("libespeak-ng.so.1")
voice, text, out = sys.argv[1], sys.argv[2], sys.argv[3]
rate = lib.espeak_Initialize(2, 500, None, 0)  # AUDIO_OUTPUT_SYNCHRONOUS
buf = bytearray()
CB = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.POINTER(ctypes.c_short), ctypes.c_int, ctypes.c_void_p)
def cb(wav, n, ev):
    if n > 0: buf.extend(ctypes.string_at(wav, n * 2))
    return 0
c = CB(cb); lib.espeak_SetSynthCallback(c)
assert lib.espeak_SetVoiceByName(voice.encode()) == 0, "voice"
lib.espeak_SetParameter(1, 150, 0)  # espeakRATE words/min
t = text.encode("utf-8")
assert lib.espeak_Synth(t, len(t) + 1, 0, 1, 0, 1, None, None) == 0, "synth"
lib.espeak_Synchronize()
with wave.open(out, "wb") as w:
    w.setnchannels(1); w.setsampwidth(2); w.setframerate(rate); w.writeframes(bytes(buf))
print(out, rate, len(buf) // 2)
