package com.vlad805.fmradio.service.fm;

/**
 * vlad805 (c) 2020
 */
public class RecordError extends Throwable {
	private final boolean mCaptureDeferred;

	public RecordError(final String message) {
		this(message, false);
	}

	private RecordError(final String message, final boolean captureDeferred) {
		super(message);
		mCaptureDeferred = captureDeferred;
	}

	public static RecordError captureDeferred(final String message) {
		return new RecordError(message, true);
	}

	public boolean isCaptureDeferred() {
		return mCaptureDeferred;
	}
}
