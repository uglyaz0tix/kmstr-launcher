import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FrameNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LabelNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.VarInsnNode;

import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.Enumeration;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.zip.Deflater;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;

/**
 * kamasutra autopatcher.
 *
 * Takes the untouched Mojang client jar and the compiled client payload
 * (net/kmstr/**, org/cef/**, net/kmstr/ui/**), applies every static hook of
 * the client to the vanilla bytecode and writes one runnable jar. This is the
 * same bytecode transformation tools/Injector.java does, but all hooks share
 * one JVM run and one zip pass, and progress is printed for the launcher:
 *
 *   BEGIN <hooks>
 *   STEP <i> <hooks> <owner>.<method> <label>
 *   DONE entries=<n>
 *
 * usage: KmstrPatcher <vanilla.jar> <out.jar> <payload.jar>
 */
public final class KmstrPatcher {

    private static final class Rule {
        final String owner;
        final String method;
        final String desc;
        final String hookClass;
        final String hookName;
        final String hookDesc;
        final String mode;
        final String loads;
        final String ret;
        final String label;

        Rule(String owner, String method, String desc, String hook, String hookName, String hookDesc,
             String mode, String loads, String ret, String label) {
            this.owner = owner;
            this.method = method;
            this.desc = desc;
            this.hookClass = hook;
            this.hookName = hookName;
            this.hookDesc = hookDesc;
            this.mode = mode;
            this.loads = loads;
            this.ret = ret;
            this.label = label;
        }
    }

    private static final String HOOK = "net/kmstr/KmstrHook";
    private static final String MOD = "net/kmstr/mod/";
    private static final String GUI = "net/kmstr/gui/";

    /** Must stay in sync with patch.ps1: one entry per injected call site. */
    private static final Rule[] RULES = {
        new Rule("enm", "a", "(JIIII)V",
                HOOK, "onKey", "(JIIII)Z", "head", "1:J,3:I,4:I,5:I,6:I", "void", "keyboard"),
        new Rule("fjv", "a", "(Leij;FJZLemz;Lfjq;Lfjw;Lorg/joml/Matrix4f;)V",
                HOOK, "renderWorld", "(Leij;)V", "tail", "1:L", "void", "world render"),
        new Rule("euw", "b", "()V",
                HOOK, "titleInit", "()Z", "head", "-", "void", "title screen"),
        new Rule("enn", "U", "()Leoc;",
                HOOK, "session", "(Leoc;)Leoc;", "tailret", "-", "void", "session"),
        new Rule("fjt", "a", "(Lfiv;FFLbdw;FLcfz;FLeij;Lfjx;I)V",
                MOD + "LowerItems", "begin", "(Leij;Lfiv;Lbdw;Lcfz;)Z", "head", "8:L,1:L,4:L,6:L", "void", "lower items: enter"),
        new Rule("fjt", "a", "(Lfiv;FFLbdw;FLcfz;FLeij;Lfjx;I)V",
                MOD + "LowerItems", "end", "(Leij;)V", "tail", "8:L", "void", "lower items: exit"),
        new Rule("fjq", "a", "(D)Lorg/joml/Matrix4f;",
                MOD + "AspectRatio", "project", "(Lorg/joml/Matrix4f;)Lorg/joml/Matrix4f;", "tailret", "-", "void", "aspect ratio"),
        new Rule("fjt", "a", "(Lfiv;FFLbdw;FLcfz;FLeij;Lfjx;I)V",
                MOD + "TransparentShield", "begin", "(Leij;Lfiv;Lbdw;Lcfz;)Z", "head", "8:L,1:L,4:L,6:L", "void", "shield: enter"),
        new Rule("fjt", "a", "(Lfiv;FFLbdw;FLcfz;FLeij;Lfjx;I)V",
                MOD + "TransparentShield", "end", "(Leij;)V", "tail", "8:L", "void", "shield: exit"),
        new Rule("fkf", "b", "(Lacq;)Lfkf;",
                MOD + "TransparentShield", "layer", "(Lfkf;Lacq;)Lfkf;", "tailret", "0:L", "void", "shield: layer"),
        new Rule("ein", "a", "(FFFF)Lein;",
                MOD + "TransparentShield", "color", "(Lein;FFFF)Lein;", "tailret", "1:F,2:F,3:F,4:F", "void", "shield: color"),
        new Rule("eow", "a", "(Leox;F)V",
                MOD + "ArmorHUD", "capture", "(Leox;F)Z", "head", "1:L,2:F", "void", "armor hud: bind"),
        new Rule("eow", "a", "(Leox;F)V",
                MOD + "ArmorHUD", "render", "()V", "tail", "-", "void", "armor hud: draw"),
        new Rule("ffa", "a", "(Lbyo;Lbfj;)V",
                MOD + "HitParticle", "capture", "(Lbyo;Lbfj;)Z", "head", "1:L,2:L", "void", "hit particles: bind"),
        new Rule("ffa", "a", "(Lbyo;Lbfj;)V",
                MOD + "HitParticle", "onAttack", "()V", "tail", "-", "void", "hit particles: draw"),
        new Rule("eti", "b", "(Ljava/lang/String;Z)Z",
                "net/kmstr/KmstrChat", "onSend", "(Ljava/lang/String;Z)Z", "head", "1:L,2:I", "1", "chat commands"),
        new Rule("eud", "<init>", "(Lenn;Lakt;Ljava/util/function/Consumer;Z)V",
                GUI + "LoadingOverlay", "bind", "(Leud;Lenn;Lakt;Ljava/util/function/Consumer;Z)V", "tail", "0:L,1:L,2:L,3:L,4:I", "void", "loading overlay: bind"),
        new Rule("eud", "a", "(Leox;IIF)V",
                GUI + "LoadingOverlay", "render", "(Leud;Leox;IIF)Z", "head", "0:L,1:L,2:I,3:I,4:F", "void", "loading overlay: draw"),
        new Rule("fex", "a", "(Lxy;)V",
                MOD + "Velocity", "onVelocity", "(Lxy;)Z", "head", "1:L", "1", "velocity"),
        new Rule("ffa", "c", "()F",
                MOD + "Reach", "reachDistance", "(F)F", "tailret", "-", "void", "reach: distance"),
        new Rule("ffa", "h", "()Z",
                MOD + "Reach", "extendedReach", "(Z)Z", "tailret", "-", "void", "reach: extended"),
        new Rule("enq", "c", "()Ljava/lang/Object;",
                MOD + "Fullbright", "gammaValue", "(Ljava/lang/Object;Lenq;)Ljava/lang/Object;", "tailret", "0:L", "void", "fullbright"),
        new Rule("fex", "a", "(Luo;)V",
                MOD + "Blink", "onSendPacket", "(Luo;)Z", "head", "1:L", "1", "blink"),
        new Rule("eow", "a", "(Leox;Lacq;F)V",
                MOD + "NoRender", "skip", "()Z", "head", "-", "void", "norender: overlay"),
        new Rule("eow", "b", "(Leox;F)V",
                MOD + "NoRender", "skip", "()Z", "head", "-", "void", "norender: spyglass"),
        new Rule("eow", "c", "(Leox;F)V",
                MOD + "NoRender", "skip", "()Z", "head", "-", "void", "norender: portal"),
        new Rule("fjq", "a", "(Leox;F)V",
                MOD + "NoRender", "skip", "()Z", "head", "-", "void", "norender: nausea"),
        new Rule("fkh", "a", "(Lenn;Leij;)V",
                MOD + "NoRender", "skip", "()Z", "head", "-", "void", "norender: overlays"),
        new Rule("fty", "a", "(Lfiv;Lsw;Leij;Lfjx;I)V",
                MOD + "Nametags", "hideVanilla", "(Lfiv;)Z", "head", "1:L", "1", "nametags: hide vanilla"),
        new Rule("fjt", "a", "(Lfiv;FFLbdw;FLcfz;FLeij;Lfjx;I)V",
                MOD + "ViewModel", "begin", "(Leij;Lfiv;Lbdw;Lcfz;)Z", "head", "8:L,1:L,4:L,6:L", "void", "viewmodel: enter"),
        new Rule("fjt", "a", "(Lfiv;FFLbdw;FLcfz;FLeij;Lfjx;I)V",
                MOD + "ViewModel", "end", "(Leij;)V", "tail", "8:L", "void", "viewmodel: exit"),
        new Rule("fjt", "a", "(Leij;Lbft;F)V",
                MOD + "SwingAnimations", "swingOffset", "(Leij;Lbft;F)Z", "head", "1:L,2:L,3:F", "1", "swing animations: swing"),
        new Rule("fjt", "b", "(Leij;Lbft;F)V",
                MOD + "SwingAnimations", "equipOffset", "(Leij;Lbft;F)Z", "head", "1:L,2:L,3:F", "1", "swing animations: equip"),
        new Rule("epj", "a", "(Lsw;Lth;Leni;)V",
                MOD + "AutoChat", "onMessage", "(Lsw;)Z", "head", "1:L", "0", "autochat"),
        new Rule("fjv", "a", "(Leij;Lorg/joml/Matrix4f;FLemz;ZLjava/lang/Runnable;)V",
                MOD + "CustomSky", "renderSky", "(Leij;Lorg/joml/Matrix4f;FLemz;Z)Z", "head", "1:L,2:L,3:F,4:L,5:I", "1", "custom sky: render"),
        new Rule("fjv", "a", "(Leij;Lorg/joml/Matrix4f;FDDD)V",
                MOD + "CustomSky", "skipClouds", "()Z", "head", "-", "1", "custom sky: clouds"),
        new Rule("few", "a", "(Leei;F)Leei;",
                MOD + "CustomSky", "skyColor", "(Leei;)Leei;", "tailret", "-", "void", "custom sky: fog colour"),
        new Rule("cpn", "a", "(Ldcb;Lcls;Lgu;Lha;Lgu;)Z",
                MOD + "XRay", "shouldDrawSide", "(Ldcb;)I", "headint", "0:L", "void", "xray"),
        new Rule("byo", "H_", "()Lsw;",
                MOD + "NameHide", "displayName", "(Lsw;Lbyo;)Lsw;", "tailret", "0:L", "void", "namehide: display name"),
        new Rule("byo", "Z", "()Lsw;",
                MOD + "NameHide", "entityName", "(Lsw;Lbfj;)Lsw;", "tailret", "0:L", "void", "namehide: name"),
        new Rule("ffb", "o", "()Lsw;",
                MOD + "NameHide", "entryName", "(Lsw;Lffb;)Lsw;", "tailret", "0:L", "void", "namehide: tab list"),
        new Rule("ewo", "a", "(Leox;IIF)V",
                MOD + "InventoryBinds", "render", "(Lewo;Leox;)V", "tail", "0:L,1:L", "void", "binds: item overlay"),
        new Rule("ewo", "a", "(DDI)Z",
                MOD + "InventoryBinds", "mouseClicked", "(Lewo;DDI)Z", "head", "0:L,1:D,3:D,5:I", "0", "binds: item click"),
        new Rule("fjv", "a", "(Lfkf;Leij;DDDLorg/joml/Matrix4f;)V",
                MOD + "ChunkAnim", "setOffset", "(Leia;FFFLfkf;Lgu;)V", "replace", "eia|a|(FFF)V|1|1:L,17:L", "", "chunk anim"),
        new Rule("fjv", "a", "(Lbfj;DDDFLeij;Lfjx;)V",
                MOD + "CoreOpt", "shouldRenderEntity", "(Lbfj;)Z", "head", "1:L", "1", "core opt: entity culling"),
    };

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable t) {
            String msg = t.getMessage();
            if (msg == null || msg.isEmpty()) msg = t.getClass().getSimpleName();
            System.out.println("FATAL " + msg.replace('\n', ' ').replace('\r', ' '));
            System.out.flush();
            t.printStackTrace();
            System.exit(1);
        }
    }

    private static void run(String[] args) throws Exception {
        if (args.length < 3) {
            System.out.println("FATAL usage: KmstrPatcher <vanilla.jar> <out.jar> <payload.jar>");
            System.exit(2);
        }
        Path in = Paths.get(args[0]);
        Path out = Paths.get(args[1]);
        Path payload = Paths.get(args[2]);
        if (!Files.isRegularFile(in)) throw new IllegalStateException("missing vanilla jar: " + in);
        if (!Files.isRegularFile(payload)) throw new IllegalStateException("missing payload jar: " + payload);

        System.out.println("BEGIN " + RULES.length);
        System.out.flush();

        Map<String, byte[]> patched = new LinkedHashMap<>();
        try (ZipFile zf = new ZipFile(in.toFile())) {
            for (int i = 0; i < RULES.length; i++) {
                Rule r = RULES[i];
                byte[] current = patched.get(r.owner);
                if (current == null) {
                    ZipEntry entry = zf.getEntry(r.owner + ".class");
                    if (entry == null) throw new IllegalStateException("no such class in vanilla jar: " + r.owner);
                    current = readAll(zf.getInputStream(entry));
                }
                patched.put(r.owner, patch(current, r, in, payload));
                System.out.println("STEP " + (i + 1) + " " + RULES.length + " " + r.owner + "." + r.method + " " + r.label);
                System.out.flush();
            }
        }

        Path parent = out.toAbsolutePath().getParent();
        if (parent != null) Files.createDirectories(parent);
        Files.deleteIfExists(out);

        int entries = 0;
        Set<String> written = new HashSet<>();
        try (ZipOutputStream zos = new ZipOutputStream(new BufferedOutputStream(Files.newOutputStream(out)))) {
            zos.setLevel(Deflater.DEFAULT_COMPRESSION);

            String manifest = "Manifest-Version: 1.0\r\nCreated-By: kamasutra\r\n\r\n";
            zos.putNextEntry(new ZipEntry("META-INF/MANIFEST.MF"));
            zos.write(manifest.getBytes("US-ASCII"));
            zos.closeEntry();
            written.add("META-INF/MANIFEST.MF");
            entries++;

            try (ZipFile zf = new ZipFile(in.toFile())) {
                Enumeration<? extends ZipEntry> it = zf.entries();
                while (it.hasMoreElements()) {
                    ZipEntry e = it.nextElement();
                    String name = e.getName();
                    if (e.isDirectory() || skip(name)) continue;
                    if (name.endsWith(".class") && patched.containsKey(name.substring(0, name.length() - 6))) continue;
                    if (!written.add(name)) continue;
                    zos.putNextEntry(new ZipEntry(name));
                    copy(zf.getInputStream(e), zos);
                    zos.closeEntry();
                    entries++;
                }
            }

            for (Map.Entry<String, byte[]> en : patched.entrySet()) {
                String name = en.getKey() + ".class";
                if (!written.add(name)) continue;
                zos.putNextEntry(new ZipEntry(name));
                zos.write(en.getValue());
                zos.closeEntry();
                entries++;
            }

            try (ZipFile zf = new ZipFile(payload.toFile())) {
                Enumeration<? extends ZipEntry> it = zf.entries();
                while (it.hasMoreElements()) {
                    ZipEntry e = it.nextElement();
                    String name = e.getName();
                    if (e.isDirectory() || skip(name)) continue;
                    if (!written.add(name)) continue;
                    zos.putNextEntry(new ZipEntry(name));
                    copy(zf.getInputStream(e), zos);
                    zos.closeEntry();
                    entries++;
                }
            }
        }

        System.out.println("DONE entries=" + entries);
        System.out.flush();
    }

    private static boolean skip(String name) {
        String n = name.toUpperCase(Locale.ROOT);
        if (n.equals("META-INF/MANIFEST.MF")) return true;
        if (!n.startsWith("META-INF/")) return false;
        return n.endsWith(".SF") || n.endsWith(".RSA") || n.endsWith(".DSA") || n.endsWith(".EC")
                || n.startsWith("META-INF/MOJANGCS");
    }

    private static InsnList loads(String spec) {
        InsnList list = new InsnList();
        if (spec == null || spec.isEmpty() || spec.equals("-")) return list;
        for (String part : spec.split(",")) {
            String[] bits = part.split(":");
            int index = Integer.parseInt(bits[0].trim());
            switch (bits[1].trim().toUpperCase(Locale.ROOT)) {
                case "I":
                    list.add(new VarInsnNode(Opcodes.ILOAD, index));
                    break;
                case "J":
                    list.add(new VarInsnNode(Opcodes.LLOAD, index));
                    break;
                case "F":
                    list.add(new VarInsnNode(Opcodes.FLOAD, index));
                    break;
                case "D":
                    list.add(new VarInsnNode(Opcodes.DLOAD, index));
                    break;
                default:
                    list.add(new VarInsnNode(Opcodes.ALOAD, index));
                    break;
            }
        }
        return list;
    }

    private static byte[] patch(byte[] bytes, Rule rule, Path a, Path b) throws Exception {
        ClassReader cr = new ClassReader(bytes);
        ClassNode node = new ClassNode();
        cr.accept(node, 0);

        MethodNode target = null;
        for (MethodNode m : node.methods) {
            boolean nameOk = m.name.equals(rule.method);
            boolean descOk = rule.desc.equals("-") || m.desc.equals(rule.desc);
            if (nameOk && descOk) {
                if (target != null && rule.desc.equals("-")) {
                    throw new IllegalStateException("ambiguous method: " + rule.method);
                }
                target = m;
            }
        }
        if (target == null) {
            throw new IllegalStateException("method not found in " + rule.owner + ": " + rule.method + rule.desc);
        }

        java.util.List<AbstractInsnNode> returns = new java.util.ArrayList<>();
        for (AbstractInsnNode insn : target.instructions) {
            int op = insn.getOpcode();
            if (op == Opcodes.RETURN || op == Opcodes.IRETURN || op == Opcodes.ARETURN
                    || op == Opcodes.LRETURN || op == Opcodes.FRETURN || op == Opcodes.DRETURN) {
                returns.add(insn);
            }
        }
        if (returns.isEmpty()) throw new IllegalStateException("no return in " + rule.owner + "." + rule.method);

        if (rule.mode.equals("headint")) {
            // head guard for int/boolean methods: hook returns -1 to continue
            // vanilla, or 0/1 to override the return value
            LabelNode cont = new LabelNode();
            InsnList insns = loads(rule.loads);
            insns.add(new MethodInsnNode(Opcodes.INVOKESTATIC, rule.hookClass, rule.hookName, rule.hookDesc, false));
            insns.add(new InsnNode(Opcodes.DUP));
            insns.add(new JumpInsnNode(Opcodes.IFLT, cont));
            insns.add(new InsnNode(Opcodes.IRETURN));
            insns.add(cont);
            insns.add(new FrameNode(Opcodes.F_SAME1, 0, null, 1, new Object[]{Opcodes.INTEGER}));
            insns.add(new InsnNode(Opcodes.POP));
            target.instructions.insert(insns);
        } else if (rule.mode.equals("replace")) {
            // replace one specific call: loads = owner|name|desc|occurrence|extraLoads
            String[] spec = rule.loads.split("\\|");
            if (spec.length < 3) throw new IllegalStateException("replace expects owner|name|desc");
            int want = spec.length >= 4 ? Integer.parseInt(spec[3].trim()) : 0;
            InsnList extra = spec.length >= 5 ? loads(spec[4].trim()) : new InsnList();
            int hits = 0;
            int replaced = 0;
            for (AbstractInsnNode insn : target.instructions) {
                if (insn instanceof MethodInsnNode) {
                    MethodInsnNode mi = (MethodInsnNode) insn;
                    if (mi.owner.equals(spec[0]) && mi.name.equals(spec[1]) && mi.desc.equals(spec[2])) {
                        hits++;
                        if (want == 0 || hits == want) {
                            if (extra.size() > 0) target.instructions.insertBefore(insn, extra);
                            target.instructions.set(insn, new MethodInsnNode(Opcodes.INVOKESTATIC,
                                    rule.hookClass, rule.hookName, rule.hookDesc, false));
                            replaced++;
                        }
                    }
                }
            }
            if (replaced == 0) throw new IllegalStateException("replace target call not found in "
                    + rule.owner + "." + rule.method);
        } else if (rule.mode.equals("tailret")) {
            for (AbstractInsnNode insn : returns) {
                InsnList list = loads(rule.loads);
                list.add(new MethodInsnNode(Opcodes.INVOKESTATIC, rule.hookClass, rule.hookName, rule.hookDesc, false));
                target.instructions.insertBefore(insn, list);
            }
        } else if (rule.mode.equals("tail")) {
            for (AbstractInsnNode insn : returns) {
                if (insn.getOpcode() != Opcodes.RETURN) {
                    throw new IllegalStateException("tail needs a void method: " + rule.owner + "." + rule.method);
                }
                InsnList list = loads(rule.loads);
                list.add(new MethodInsnNode(Opcodes.INVOKESTATIC, rule.hookClass, rule.hookName, rule.hookDesc, false));
                target.instructions.insertBefore(insn, list);
            }
        } else {
            AbstractInsnNode first = null;
            for (AbstractInsnNode insn : returns) {
                if (insn.getOpcode() == Opcodes.RETURN) {
                    first = insn;
                    break;
                }
            }
            if (first == null && !rule.ret.equals("void")) first = returns.get(0);
            if (first == null) {
                throw new IllegalStateException("head guard needs a void method: " + rule.owner + "." + rule.method);
            }
            LabelNode cont = new LabelNode();
            InsnList insns = loads(rule.loads);
            insns.add(new MethodInsnNode(Opcodes.INVOKESTATIC, rule.hookClass, rule.hookName, rule.hookDesc, false));
            insns.add(new JumpInsnNode(Opcodes.IFEQ, cont));
            if (!rule.ret.equals("void")) {
                if (!target.desc.endsWith(")V")) {
                    insns.add(new InsnNode(rule.ret.equals("1") ? Opcodes.ICONST_1 : Opcodes.ICONST_0));
                    insns.add(new InsnNode(Opcodes.IRETURN));
                } else {
                    // void target: the guard's int was already consumed by IFEQ
                    insns.add(new InsnNode(Opcodes.RETURN));
                }
            } else {
                if (!target.desc.endsWith(")V")) {
                    throw new IllegalStateException("head guard with ret=void needs a void method: "
                            + rule.owner + "." + rule.method + rule.desc);
                }
                insns.add(new InsnNode(Opcodes.RETURN));
            }
            insns.add(cont);
            insns.add(new FrameNode(Opcodes.F_SAME, 0, null, 0, null));
            target.instructions.insert(insns);
        }

        // Only maxs are recomputed: the class is already fully framed, and the
        // head injection supplies its own frame. Recomputing every frame of the
        // large obfuscated render methods trips ASM's frame merger.
        ClassWriter cw = new ClassWriter(ClassWriter.COMPUTE_MAXS);
        node.accept(cw);
        return cw.toByteArray();
    }

    private static byte[] readAll(InputStream in) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        copy(in, bos);
        return bos.toByteArray();
    }

    private static void copy(InputStream in, OutputStream out) throws IOException {
        byte[] buf = new byte[16384];
        int n;
        try {
            while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
        } finally {
            in.close();
        }
    }
}
