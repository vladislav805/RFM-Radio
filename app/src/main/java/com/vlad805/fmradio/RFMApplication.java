package com.vlad805.fmradio;

import android.app.Application;
import android.app.Activity;
import android.os.Bundle;

import androidx.annotation.NonNull;
import androidx.appcompat.app.AppCompatDelegate;

import com.vlad805.fmradio.enums.AppTheme;

import java.util.Set;
import java.util.concurrent.CopyOnWriteArraySet;

public final class RFMApplication extends Application {
	public interface VisibilityListener {
		void onAppBecameVisible();
	}

	private final Set<VisibilityListener> visibilityListeners = new CopyOnWriteArraySet<>();
	private int startedActivities;

	public boolean hasVisibleActivity() {
		return startedActivities > 0;
	}

	public void addVisibilityListener(@NonNull final VisibilityListener listener) {
		visibilityListeners.add(listener);
	}

	public void removeVisibilityListener(@NonNull final VisibilityListener listener) {
		visibilityListeners.remove(listener);
	}

	void notifyActivityStarted() {
		final boolean becameVisible = startedActivities == 0;
		startedActivities++;

		if (becameVisible) {
			for (final VisibilityListener listener : visibilityListeners) {
				listener.onAppBecameVisible();
			}
		}
	}

	void notifyActivityStopped() {
		if (startedActivities > 0) {
			startedActivities--;
		}
	}

	@Override
	public void onCreate() {
		super.onCreate();
		registerActivityLifecycleCallbacks(new ActivityLifecycleCallbacks() {
			public void onActivityStarted(Activity activity) { notifyActivityStarted(); }
			public void onActivityStopped(Activity activity) { notifyActivityStopped(); }
			public void onActivityCreated(Activity activity, Bundle state) {}
			public void onActivityResumed(Activity activity) {}
			public void onActivityPaused(Activity activity) {}
			public void onActivitySaveInstanceState(Activity activity, Bundle state) {}
			public void onActivityDestroyed(Activity activity) {}
		});
		applyTheme(Storage.get(this).getAppTheme());
	}

	public static void applyTheme(@NonNull final AppTheme theme) {
		AppCompatDelegate.setDefaultNightMode(theme.getNightMode());
	}
}
