import com.acme.clipcascade.config.ClipCascadeProperties;
import com.acme.clipcascade.service.BruteForceProtectionService;
import com.acme.clipcascade.utils.TimeUtility;
import com.fasterxml.jackson.databind.ObjectMapper;
import java.lang.reflect.*;

public class LockoutReferenceProbe {
    static void set(Object o, String name, Object value) throws Exception {
        Field f = o.getClass().getDeclaredField(name); f.setAccessible(true); f.set(o, value);
    }
    static void check(boolean value, String name) {
        if (!value) throw new AssertionError(name);
        System.out.println("PASS " + name);
    }
    public static void main(String[] args) throws Exception {
        var c = new ClipCascadeProperties();
        set(c, "bfaCacheEnabled", false);
        set(c, "maxUniqueIpAttempts", 2);
        set(c, "maxAttemptsPerIp", 2);
        set(c, "lockTimeoutSeconds", 60);
        set(c, "lockTimeoutScalingFactor", 2);
        var s = new BruteForceProtectionService(null, c, new ObjectMapper());
        check(s.recordAndValidateAttempt("probe"), "first attempt allowed");
        check(s.recordAndValidateAttempt("probe"), "threshold attempt allowed");
        check(!s.recordAndValidateAttempt("probe"), "next attempt denied");
        s.unlockUser("probe");
        var before = s.getTracker().get("probe").getIpAccessDetails().get("0.0.0.0");
        check(before.getLockCount() == 1 && before.getAttempts() == 0, "unlock preserves escalation and count");
        check(s.recordAndValidateAttempt("probe"), "attempt after unlock allowed");
        check(s.recordAndValidateAttempt("probe"), "second threshold allowed");
        check(!s.recordAndValidateAttempt("probe"), "new lock established");
        s.removeIpDetails("probe"); // delayed success from an older verification
        check(s.recordAndValidateAttempt("probe"), "BUG late success erases newer lock");
        set(c, "lockTimeoutSeconds", Integer.MAX_VALUE);
        Method scaled = s.getClass().getDeclaredMethod("getLockoutEndTimeWithScalingFactor", int.class);
        scaled.setAccessible(true);
        long deadline = (Long) scaled.invoke(s, 1);
        check(deadline < TimeUtility.getCurrentTimeInSeconds(), "BUG positive duration overflow produces expired deadline");
        s.removeUser("probe");
        try {
            s.removeIpDetails("probe");
            throw new AssertionError("expected missing tracker failure");
        } catch (NullPointerException expected) {
            System.out.println("PASS BUG success after tracker removal throws NullPointerException");
        }
    }
}
