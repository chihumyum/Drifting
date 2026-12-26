package cc.drifting.next;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyPermanentlyInvalidatedException;
import android.security.keystore.KeyProperties;

import java.io.IOException;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.security.UnrecoverableKeyException;
import java.util.Arrays;

import javax.crypto.AEADBadTagException;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * Seals what the app must keep to itself with a key that never leaves Android's Keystore.
 *
 * <p>The Keystore keeps keys, not passwords, so the app keeps the sealed values in files of its own
 * (dr-platform's {@code secrets::sealed}), which nobody reads without the key: not from a copy of
 * the phone, and not on another one. Any thread.
 */
final class Vault {
    private static final String STORE = "AndroidKeyStore";
    private static final String KEY = "drifting.secrets";
    private static final String CIPHER = "AES/GCM/NoPadding";
    private static final int TAG_BITS = 128;

    private Vault() {}

    /**
     * Seals {@code plain} for {@code owner}, whose name it cannot be opened without: how long the
     * nonce is, the nonce, the sealed bytes.
     */
    static synchronized byte[] seal(byte[] plain, byte[] owner)
            throws GeneralSecurityException, IOException {
        SecretKey key = key();
        Cipher cipher = Cipher.getInstance(CIPHER);
        if (key == null) {
            key = makeKey();
        }
        try {
            cipher.init(Cipher.ENCRYPT_MODE, key);
        } catch (KeyPermanentlyInvalidatedException gone) {
            cipher.init(Cipher.ENCRYPT_MODE, makeKey());
        }
        cipher.updateAAD(owner);
        byte[] nonce = cipher.getIV();
        byte[] body = cipher.doFinal(plain);
        byte[] sealed = new byte[1 + nonce.length + body.length];
        sealed[0] = (byte) nonce.length;
        System.arraycopy(nonce, 0, sealed, 1, nonce.length);
        System.arraycopy(body, 0, sealed, 1 + nonce.length, body.length);
        return sealed;
    }

    /**
     * Opens what {@link #seal} made for {@code owner}; null when nobody can any more (the key is
     * gone, or it is not what was sealed). A Keystore that does not answer throws instead.
     */
    static synchronized byte[] unseal(byte[] sealed, byte[] owner)
            throws GeneralSecurityException, IOException {
        int nonce = sealed.length == 0 ? 0 : sealed[0];
        if (nonce <= 0 || sealed.length < 1 + nonce + TAG_BITS / 8) {
            return null;
        }
        try {
            SecretKey key = key();
            if (key == null) {
                return null;
            }
            Cipher cipher = Cipher.getInstance(CIPHER);
            cipher.init(Cipher.DECRYPT_MODE, key,
                    new GCMParameterSpec(TAG_BITS, Arrays.copyOfRange(sealed, 1, 1 + nonce)));
            cipher.updateAAD(owner);
            return cipher.doFinal(sealed, 1 + nonce, sealed.length - 1 - nonce);
        } catch (AEADBadTagException | KeyPermanentlyInvalidatedException
                | UnrecoverableKeyException gone) {
            return null;
        }
    }

    private static SecretKey key() throws GeneralSecurityException, IOException {
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        return (SecretKey) store.getKey(KEY, null);
    }

    private static SecretKey makeKey() throws GeneralSecurityException {
        KeyGenerator maker = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
        maker.init(new KeyGenParameterSpec.Builder(KEY,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build());
        return maker.generateKey();
    }
}
