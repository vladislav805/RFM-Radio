package com.vlad805.fmradio.service.fm.implementation;

import com.vlad805.fmradio.enums.TunerDriver;

import java.lang.reflect.Field;

public final class NativeTestSupport {
    private NativeTestSupport() {}

    public static NativeTunerController controller(TunerDriver driver, Runnable killByName) {
        return new NativeTunerController(null, driver, null, killByName);
    }

    public static void set(Object target, String name, Object value) throws Exception {
        set(target.getClass(), target, name, value);
    }

    public static void set(Class<?> type, Object target, String name, Object value) throws Exception {
        Field field = type.getDeclaredField(name);
        field.setAccessible(true);
        field.set(target, value);
    }
}
