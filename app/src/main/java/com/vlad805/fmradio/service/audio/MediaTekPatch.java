package com.vlad805.fmradio.service.audio;

import android.media.AudioManager;

import androidx.annotation.Keep;

import java.lang.reflect.Array;
import java.lang.reflect.Method;
import java.util.ArrayList;

/**
 * Entry point for app_process. The parent holds stdin open for the patch lifetime.
 * Use platform classes only. Never release someone else's patch or change force-use.
 */
@Keep
public final class MediaTekPatch {
    private static final int FM_TUNER = 0x80002000;
    private static final int SPEAKER = 2;
    private static final int HEADSET = 4;
    private static final int HEADPHONES = 8;

    public static void main(String[] args) {
        try {
            run(args[0]);
            System.exit(0);
        } catch (Throwable failure) {
            System.err.println("FM_PATCH_ERROR " + failure);
            System.exit(1);
        }
    }

    private static void run(String output) throws Exception {
        final Class<?> device = Class.forName("android.media.AudioDevicePort");
        final Class<?> port = Class.forName("android.media.AudioPort");
        final Class<?> config = Class.forName("android.media.AudioPortConfig");
        final Class<?> patch = Class.forName("android.media.AudioPatch");
        final Method release = AudioManager.class.getMethod("releaseAudioPatch", patch);
        final ArrayList<Object> ports = new ArrayList<>();
        check("list", AudioManager.class.getMethod("listAudioPorts", ArrayList.class).invoke(null, ports));
        Object input = null;
        Object sink = null;
        for (Object candidate : ports) {
            if (!device.isInstance(candidate)) {
                continue;
            }
            final int type = (int) device.getMethod("type").invoke(candidate);
            if (type == FM_TUNER) {
                input = candidate;
            } else if (("SPEAKER".equals(output) && type == SPEAKER)
                    || ("HEADPHONES".equals(output) && (type == HEADSET || type == HEADPHONES))) {
                sink = candidate;
            }
        }
        if (input == null || sink == null) {
            throw new IllegalStateException(input == null ? "FM_TUNER unavailable" : output + " unavailable");
        }
        final Object sources = Array.newInstance(config, 1);
        final Object sinks = Array.newInstance(config, 1);
        final Method active = port.getMethod("activeConfig");
        Array.set(sources, 0, active.invoke(input));
        Array.set(sinks, 0, active.invoke(sink));
        if (Array.get(sources, 0) == null || Array.get(sinks, 0) == null) {
            throw new IllegalStateException("Missing active port configuration");
        }
        final Object handle = Array.newInstance(patch, 1);
        final Method create = AudioManager.class.getMethod(
                "createAudioPatch", handle.getClass(), sources.getClass(), sinks.getClass());
        check("create", create.invoke(null, handle, sources, sinks));
        try {
            System.out.println("FM_PATCH_READY");
            System.out.flush();
            System.in.read();
        } finally {
            check("release", release.invoke(null, Array.get(handle, 0)));
        }
    }

    private static void check(String operation, Object status) {
        if ((int) status != 0) {
            throw new IllegalStateException(operation + " returned " + status);
        }
    }
}
