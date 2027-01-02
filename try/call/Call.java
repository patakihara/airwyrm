package test.call;

import android.app.Activity;
import android.content.Intent;
import android.media.*;
import android.os.Bundle;
import android.util.Log;

/** A call as an app such as WhatsApp makes it. Each start does the steps in `do`, by commas: focus, mode, unfocus, end. */
public class Call extends Activity {
    private AudioManager audio;
    private AudioFocusRequest focus;
    private AudioTrack voice;

    @Override protected void onCreate(Bundle kept) {
        super.onCreate(kept);
        audio = getSystemService(AudioManager.class);
        doAll(getIntent());
    }

    @Override protected void onNewIntent(Intent intent) { super.onNewIntent(intent); doAll(intent); }

    private void doAll(Intent intent) {
        String steps = intent.getStringExtra("do");
        for (String step : steps == null ? new String[0] : steps.split(",")) {
            switch (step) {
                case "focus":
                    focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setAudioAttributes(speech()).setOnAudioFocusChangeListener(change -> {}).build();
                    audio.requestAudioFocus(focus);
                    break;
                case "unfocus": if (focus != null) audio.abandonAudioFocusRequest(focus); focus = null; break;
                case "mode": audio.setMode(AudioManager.MODE_IN_COMMUNICATION); speak(); break;
                case "end": audio.setMode(AudioManager.MODE_NORMAL); if (voice != null) voice.release(); voice = null; break;
            }
            Log.i("TestCall", step + ": mode " + audio.getMode());
        }
    }

    private static AudioAttributes speech() {
        return new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build();
    }

    /** Silence, without which Android takes the mode back after some seconds. */
    private void speak() {
        AudioFormat format = new AudioFormat.Builder().setSampleRate(16000).setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build();
        short[] silence = new short[16000];
        voice = new AudioTrack.Builder().setAudioAttributes(speech()).setAudioFormat(format).setTransferMode(AudioTrack.MODE_STATIC).setBufferSizeInBytes(silence.length * 2).build();
        voice.write(silence, 0, silence.length);
        voice.setLoopPoints(0, silence.length, -1);
        voice.play();
    }
}
