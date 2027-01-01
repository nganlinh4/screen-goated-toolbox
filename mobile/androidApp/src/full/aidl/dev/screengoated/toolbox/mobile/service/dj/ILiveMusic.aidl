package dev.screengoated.toolbox.mobile.service.dj;

import android.os.ParcelFileDescriptor;

/** The music engine in its own process. */
interface ILiveMusic {
    /** Null when this phone is fast enough, and otherwise why not. Needs only the code of the engine. */
    String fits(String folder);

    /** Starts to play. Everything else goes through the two pipes. */
    oneway void play(String folder, in ParcelFileDescriptor commands, in ParcelFileDescriptor events);
}
