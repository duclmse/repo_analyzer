import sun.misc.Unsafe;

/**
 * Uses an internal JDK API — triggers the forbidden-import rule.
 */
public class ForbiddenImport {

    public void doSomething() {
        System.out.println("ForbiddenImport");
    }
}
