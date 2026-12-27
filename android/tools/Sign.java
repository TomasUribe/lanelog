import com.android.apksig.ApkSigner;
import com.android.apksig.ApkVerifier;
import java.io.*;
import java.security.*;
import java.security.cert.X509Certificate;
import java.util.*;

/** java Sign keystore passwordFile in.apk out.apk */
public class Sign {
    public static void main(String[] a) throws Exception {
        char[] pass = new String(java.nio.file.Files.readAllBytes(new File(a[1]).toPath())).trim().toCharArray();
        KeyStore k = KeyStore.getInstance("PKCS12");
        try (InputStream i = new FileInputStream(a[0])) { k.load(i, pass); }
        String alias = k.aliases().nextElement();
        ApkSigner.SignerConfig c = new ApkSigner.SignerConfig.Builder("lanelog", (PrivateKey) k.getKey(alias, pass),
            Collections.singletonList((X509Certificate) k.getCertificate(alias))).build();
        new ApkSigner.Builder(Collections.singletonList(c)).setInputApk(new File(a[2])).setOutputApk(new File(a[3]))
            .setAlignmentPreserved(false).setMinSdkVersion(29).build().sign();
        ApkVerifier.Result r = new ApkVerifier.Builder(new File(a[3])).setMinCheckedPlatformVersion(29).build().verify();
        if (!r.isVerified()) throw new SignatureException(r.getErrors().toString());
        System.out.println("signed and verified, v2 " + r.isVerifiedUsingV2Scheme() + ", v3 " + r.isVerifiedUsingV3Scheme());
    }
}
