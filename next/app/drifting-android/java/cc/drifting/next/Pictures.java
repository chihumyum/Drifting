package cc.drifting.next;

import android.graphics.Bitmap;
import android.graphics.ColorSpace;
import android.graphics.ImageDecoder;
import android.os.Build;
import android.util.Size;

import java.io.IOException;
import java.nio.ByteBuffer;

/** Pictures only the system can decode: a phone's own photos (HEIC) and AVIF. Any thread. */
final class Pictures {
    private Pictures() {}

    /** Thrown to stop at the header: how large the picture is was all that was asked. */
    private static final class Enough extends RuntimeException {
        private static final long serialVersionUID = 1;
    }

    /**
     * {@code {int[] {width, height}, byte[] rgba}}: upright, straight RGBA, no side longer than {@code
     * side}. With 0 for {@code side} the size it has, and null for the pixels. Null before Android 9,
     * which has no such decoder.
     */
    static Object[] decode(byte[] picture, int side) throws IOException {
        if (Build.VERSION.SDK_INT < 28) {
            return null;
        }
        int[] size = new int[2];
        Bitmap bitmap;
        try {
            bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(picture)),
                    (decoder, info, source) -> {
                        Size whole = info.getSize();
                        size[0] = whole.getWidth();
                        size[1] = whole.getHeight();
                        if (side == 0) {
                            throw new Enough();
                        }
                        double by = Math.min(1.0, (double) side / Math.max(size[0], size[1]));
                        decoder.setTargetSize((int) Math.max(1, Math.round(size[0] * by)),
                                (int) Math.max(1, Math.round(size[1] * by)));
                        decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
                        decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB));
                        decoder.setUnpremultipliedRequired(true);
                    });
        } catch (Enough known) {
            return new Object[] {size, null};
        }
        if (bitmap.getConfig() != Bitmap.Config.ARGB_8888) {
            // One with more than 8 bits a channel.
            bitmap = bitmap.copy(Bitmap.Config.ARGB_8888, false);
        }
        size[0] = bitmap.getWidth();
        size[1] = bitmap.getHeight();
        if (bitmap.getRowBytes() != size[0] * 4) {
            throw new IOException("rows with a gap between them");
        }
        byte[] rgba = new byte[bitmap.getByteCount()];
        bitmap.copyPixelsToBuffer(ByteBuffer.wrap(rgba));
        bitmap.recycle();
        return new Object[] {size, rgba};
    }
}
