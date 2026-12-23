// Signs an APK and checks the result:  java -cp apksig.jar Sign.java <in> <out> <keystore> <password file> <alias> <certificate SHA-256>
// Prints "<package> <versionCode>". It needs no Android SDK. An APK from ../android's build is aligned already, and stays so.
import com.android.apksig.ApkSigner;
import com.android.apksig.ApkVerifier;
import com.android.apksig.apk.ApkUtils;
import com.android.apksig.util.DataSources;
import java.io.File;
import java.io.RandomAccessFile;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.security.PrivateKey;
import java.security.cert.X509Certificate;
import java.util.HexFormat;
import java.util.List;

@SuppressWarnings("deprecation")
public class Sign {
    static String print(X509Certificate c) throws Exception { return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(c.getEncoded())); }
    public static void main(String[] a) throws Exception {
        char[] password = Files.readString(Path.of(a[3])).strip().toCharArray();
        KeyStore k = KeyStore.getInstance(new File(a[2]), password);
        X509Certificate cert = (X509Certificate) k.getCertificate(a[4]);
        if (!print(cert).equalsIgnoreCase(a[5])) { System.err.println("this isn't the registered key"); System.exit(1); }
        var signer = new ApkSigner.SignerConfig.Builder("CORVAX", (PrivateKey) k.getKey(a[4], password), List.of(cert)).build();
        new ApkSigner.Builder(List.of(signer)).setInputApk(new File(a[0])).setOutputApk(new File(a[1])).setV1SigningEnabled(false).setV2SigningEnabled(true).setV3SigningEnabled(true).build().sign();
        var r = new ApkVerifier.Builder(new File(a[1])).build().verify();
        if (!r.isVerified() || r.getSignerCertificates().size() != 1 || !print(r.getSignerCertificates().get(0)).equalsIgnoreCase(a[5])) { System.err.println("the signature is wrong: " + r.getErrors()); System.exit(1); }
        try (var f = new RandomAccessFile(a[1], "r")) {
            var m = ApkUtils.getAndroidManifest(DataSources.asDataSource(f));
            System.out.println(ApkUtils.getPackageNameFromBinaryAndroidManifest(m.duplicate()) + " " + ApkUtils.getVersionCodeFromBinaryAndroidManifest(m.duplicate()));
        }
    }
}
