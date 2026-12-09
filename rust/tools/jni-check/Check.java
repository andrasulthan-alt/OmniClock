import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;
import java.util.regex.*;

/**
 * Checks every JNI call listed by extract.py against the Android SDK: the class exists,
 * the method, constructor or field exists with exactly that signature, is public, and
 * is static or not as the call expects.
 *
 * Usage: java -cp .:android.jar Check calls.json
 */
public class Check {
    static String desc(Class<?> c) {
        if (c.isArray()) return "[" + desc(c.getComponentType());
        if (c == int.class) return "I"; if (c == long.class) return "J"; if (c == boolean.class) return "Z";
        if (c == float.class) return "F"; if (c == double.class) return "D"; if (c == void.class) return "V";
        if (c == byte.class) return "B"; if (c == char.class) return "C"; if (c == short.class) return "S";
        return "L" + c.getName().replace('.', '/') + ";";
    }
    static String desc(Class<?>[] ps, Class<?> r) {
        StringBuilder b = new StringBuilder("(");
        for (Class<?> p : ps) b.append(desc(p));
        return b.append(")").append(desc(r)).toString();
    }
    static Method find(Class<?> c, String name, String sig, Set<Class<?>> seen) {
        if (c == null || !seen.add(c)) return null;
        for (Method m : c.getDeclaredMethods())
            if (m.getName().equals(name) && desc(m.getParameterTypes(), m.getReturnType()).equals(sig)) return m;
        Method m = find(c.getSuperclass(), name, sig, seen);
        if (m != null) return m;
        for (Class<?> i : c.getInterfaces()) { m = find(i, name, sig, seen); if (m != null) return m; }
        return null;
    }
    static Field field(Class<?> c, String name) {
        for (; c != null; c = c.getSuperclass()) try { return c.getDeclaredField(name); } catch (NoSuchFieldException e) { }
        return null;
    }
    public static void main(String[] a) throws Exception {
        String json = new String(Files.readAllBytes(Paths.get(a[0])));
        Matcher m = Pattern.compile("\"kind\": \"(\\w+)\",\\s*\"cls\": \"([^\"]+)\",\\s*\"name\": \"([^\"]+)\",\\s*\"sig\": \"([^\"]+)\"[\\s\\S]*?\"line\": (\\d+)").matcher(json);
        int n = 0, bad = 0;
        ClassLoader cl = Check.class.getClassLoader();
        while (m.find()) {
            n++;
            String kind = m.group(1), cls = m.group(2), name = m.group(3), sig = m.group(4), line = m.group(5);
            String err = null;
            try {
                Class<?> c = Class.forName(cls.replace('/', '.'), false, cl);
                if (kind.equals("new")) {
                    boolean ok = false;
                    for (Constructor<?> k : c.getDeclaredConstructors())
                        if (desc(k.getParameterTypes(), void.class).equals(sig) && Modifier.isPublic(k.getModifiers())) ok = true;
                    if (!ok) err = "no public constructor " + sig;
                    if (Modifier.isAbstract(c.getModifiers())) err = "abstract class";
                } else if (kind.endsWith("field")) {
                    Field f = field(c, name);
                    if (f == null) err = "no field";
                    else {
                        if (!desc(f.getType()).equals(sig)) err = "field type " + desc(f.getType());
                        if (Modifier.isStatic(f.getModifiers()) != kind.equals("sfield")) err = "static mismatch";
                        if (!Modifier.isPublic(f.getModifiers())) err = "not public";
                    }
                } else {
                    Method me = find(c, name, sig, new HashSet<>());
                    if (me == null) err = "no method";
                    else {
                        if (Modifier.isStatic(me.getModifiers()) != kind.equals("scall")) err = "static mismatch";
                        if (!Modifier.isPublic(me.getModifiers())) err = "not public";
                    }
                }
            } catch (ClassNotFoundException e) { err = "no class"; }
            if (err != null) { bad++; System.out.println("line " + line + ": " + kind + " " + cls + "." + name + sig + " -> " + err); }
        }
        System.out.println(n + " checked, " + bad + " problems");
        if (bad > 0 || n == 0) System.exit(1);
    }
}
