// Generates tests/fixtures/kat/*.json by calling the Scala bot (target/kat/wowchat.jar).
// Run: jshell --class-path target/kat/wowchat.jar tools/kat/gen.jsh   (from the repo root)
import java.nio.file.*;
import java.util.*;
import java.security.MessageDigest;
import io.netty.buffer.*;
import wowchat.realm.*;
import wowchat.game.*;
import wowchat.game.warden.*;

String hex(byte[] b) { StringBuilder s = new StringBuilder(); for (byte x : b) s.append(String.format("%02x", x & 0xFF)); return s.toString(); }
byte[] bytes(Random r, int n) { byte[] b = new byte[n]; r.nextBytes(b); return b; }
byte[] rev(byte[] b) { byte[] o = new byte[b.length]; for (int i = 0; i < b.length; i++) o[i] = b[b.length - 1 - i]; return o; }
byte[] be32(int v) { return new byte[]{(byte) (v >>> 24), (byte) (v >>> 16), (byte) (v >>> 8), (byte) v}; }
String q(String s) { return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\""; }
String arr(List<String> items) { return "[" + String.join(",", items) + "]"; }
void write(String name, String json) throws Exception {
    Path p = Paths.get("tests/fixtures/kat/" + name + ".json");
    Files.createDirectories(p.getParent());
    Files.writeString(p, json + "\n");
    System.out.println("wrote " + p);
}
BigNumber bn(byte[] beBytes) { return BigNumber$.MODULE$.apply(beBytes.clone(), false); }

// ---- SRP6: server values are given in wire order (little endian), as the realm server sends them
String N_HEX = "894B645E89E1535BBDAD5B8B290650530801B18EBFBF5E8FAB3C82872A3E9BB7";
List<String> srp = new ArrayList<>();
String[][] users = {{"TESTBOT", "secret"}, {"A", "p"}, {"SIXTEENCHARSNAME", "Pass With Spaces"}};
for (int i = 0; i < users.length; i++) {
    Random r = new Random(1000 + i);
    byte[] nBe = new java.math.BigInteger(N_HEX, 16).toByteArray(); if (nBe[0] == 0) nBe = Arrays.copyOfRange(nBe, 1, nBe.length);
    byte[] nWire = rev(nBe), gWire = {7}, bWire = bytes(r, 32), sWire = bytes(r, 32);
    bWire[31] &= 0x7F; // keep B below N
    byte[] aBe = bytes(r, 19); aBe[0] |= 0x01;
    SRPClient c = new SRPClient();
    c.a_$eq(bn(aBe));
    byte[] account = users[i][0].getBytes("UTF-8");
    c.step1(account, users[i][1], bn(rev(bWire)), bn(rev(gWire)), bn(rev(nWire)), bn(rev(sWire)));
    byte[] aWire = c.A().asByteArray(32, true), m1 = c.M().asByteArray(20, false), k = c.K().asByteArray(40, true);
    byte[] m2 = c.generateHashLogonProof();
    srp.add("{" + String.join(",", "\"account\":" + q(users[i][0]), "\"password\":" + q(users[i][1]),
        "\"a\":" + q(hex(aBe)), "\"B\":" + q(hex(bWire)), "\"g\":" + q(hex(gWire)), "\"N\":" + q(hex(nWire)),
        "\"s\":" + q(hex(sWire)), "\"A\":" + q(hex(aWire)), "\"M1\":" + q(hex(m1)), "\"K\":" + q(hex(k)),
        "\"M2_expected\":" + q(hex(m2))) + "}");
}
write("srp", arr(srp));

// ---- RC4
List<String> rc4 = new ArrayList<>();
for (int i = 0; i < 2; i++) {
    Random r = new Random(2000 + i);
    byte[] key = bytes(r, 16 + i * 4), in = bytes(r, 64);
    rc4.add("{\"key\":" + q(hex(key)) + ",\"in\":" + q(hex(in)) + ",\"out\":" + q(hex(new RC4(key).cryptToByteArray(in))) + "}");
}
write("rc4", arr(rc4));

// ---- Header crypt: three consecutive headers per direction, one instance per key
String crypt(String kind, GameHeaderCrypt c, byte[] key, Random r) {
    c.init(key);
    List<String> ei = new ArrayList<>(), eo = new ArrayList<>(), di = new ArrayList<>(), dout = new ArrayList<>();
    for (int n = 0; n < 3; n++) {
        byte[] e = bytes(r, 6); ei.add(q(hex(e))); eo.add(q(hex(c.encrypt(e.clone()))));
        byte[] d = bytes(r, 4); di.add(q(hex(d))); dout.add(q(hex(c.decrypt(d.clone()))));
    }
    return "{\"session_key\":" + q(hex(key)) + ",\"encrypt_in\":" + arr(ei) + ",\"encrypt_out\":" + arr(eo)
        + ",\"decrypt_in\":" + arr(di) + ",\"decrypt_out\":" + arr(dout) + "}";
}
List<String> basic = new ArrayList<>(), tbc = new ArrayList<>(), wotlk = new ArrayList<>(), mop = new ArrayList<>();
for (int i = 0; i < 2; i++) {
    byte[] key = bytes(new Random(3000 + i), 40);
    basic.add(crypt("basic", new GameHeaderCrypt(), key, new Random(3100 + i)));
    tbc.add(crypt("tbc", new GameHeaderCryptTBC(), key, new Random(3200 + i)));
    wotlk.add(crypt("wotlk", new GameHeaderCryptWotLK(), key, new Random(3300 + i)));
    mop.add(crypt("mop", new GameHeaderCryptMoP(), key, new Random(3400 + i)));
}
write("header_crypt", "{\"basic\":" + arr(basic) + ",\"tbc\":" + arr(tbc) + ",\"wotlk\":" + arr(wotlk)
    + ",\"mop\":" + arr(mop) + "}");

// ---- CoA hardware ID trailer
List<String> hwid = new ArrayList<>();
for (String id : new String[]{"TESTBOT", "testbot", "  Test-Bot ", "a-very-long-identity-with-üñíçødé"}) {
    hwid.add("{\"identity\":" + q(id) + ",\"uuid\":" + q(HardwareIdTrailer$.MODULE$.uuidOf(id))
        + ",\"trailer\":" + q(hex(HardwareIdTrailer$.MODULE$.forIdentity(id))) + "}");
}
write("hwid", arr(hwid));

// ---- SHA1Randx
byte[] randxSeed = bytes(new Random(4000), 40);
SHA1Randx randx = new SHA1Randx(randxSeed);
List<String> outs = new ArrayList<>();
for (int i = 0; i < 4; i++) outs.add(q(hex(randx.generate(16))));
write("sha1randx", "[{\"seed\":" + q(hex(randxSeed)) + ",\"outputs\":" + arr(outs) + "}]");

// ---- WotLK auth session body (CMSG_AUTH_SESSION). The Scala method is protected inside a Netty
// handler, so its byte writing is replicated here; addon_info is read from the Scala source itself.
byte[] addonInfo() throws Exception {
    Process p = new ProcessBuilder("git", "show", "master:src/main/scala/wowchat/game/GamePacketHandlerWotLK.scala").start();
    String src = new String(p.getInputStream().readAllBytes(), "UTF-8");
    int at = src.indexOf("addonInfo: Array[Byte] = Array(");
    String body = src.substring(src.indexOf('(', at) + 1, src.indexOf(')', at));
    String[] parts = body.replaceAll("\\s", "").split(",");
    byte[] out = new byte[parts.length];
    for (int i = 0; i < parts.length; i++) out[i] = (byte) Integer.parseInt(parts[i].substring(2), 16);
    return out;
}
byte[] addon = addonInfo();
List<String> auth = new ArrayList<>();
int[][] seeds = {{0x11223344, 0x55667788}, {0xDEADBEEF, 0x0BADF00D}};
for (int i = 0; i < 2; i++) {
    byte[] account = (i == 0 ? "TESTBOT" : "SIXTEENCHARSNAME").getBytes("UTF-8");
    byte[] sessionKey = bytes(new Random(5000 + i), 40);
    int build = 12340, realmId = 1 + i * 6, serverSeed = seeds[i][0], clientSeed = seeds[i][1];
    ByteBuf out = Unpooled.buffer();
    out.writeShortLE(0); out.writeIntLE(build); out.writeIntLE(0);
    out.writeBytes(account); out.writeByte(0);
    out.writeInt(0); out.writeInt(clientSeed); out.writeIntLE(0); out.writeIntLE(0); out.writeIntLE(realmId); out.writeLongLE(3);
    MessageDigest md = MessageDigest.getInstance("SHA1");
    md.update(account); md.update(new byte[4]); md.update(be32(clientSeed)); md.update(be32(serverSeed)); md.update(sessionKey);
    out.writeBytes(md.digest()); out.writeBytes(addon);
    auth.add("{" + String.join(",", "\"account\":" + q(new String(account, "UTF-8")), "\"build\":" + build,
        "\"realm_id\":" + realmId, "\"server_seed\":" + Integer.toUnsignedString(serverSeed),
        "\"client_seed\":" + Integer.toUnsignedString(clientSeed), "\"session_key\":" + q(hex(sessionKey)),
        "\"addon_info\":" + q(hex(addon)), "\"payload\":" + q(hex(ByteBufUtil.getBytes(out)))) + "}");
}
write("auth_session", arr(auth));

// ---- Warden: server messages encrypted the way the server does, fed to the Scala handler in order
byte[] wardenKey = bytes(new Random(6000), 40);
SHA1Randx serverSide = new SHA1Randx(wardenKey);
serverSide.generate(16);
RC4 serverCrypt = new RC4(serverSide.generate(16));
WardenHandler warden = new WardenHandler(wardenKey);
List<String> steps = new ArrayList<>();
byte[] moduleUse = new byte[1 + 16 + 16 + 4]; moduleUse[0] = 0x00;
System.arraycopy(bytes(new Random(6100), 32), 0, moduleUse, 1, 32);
moduleUse[33] = 0x10; moduleUse[34] = 0x27; // module length 10000, little endian
byte[] cheat = new byte[]{0x02, 0x05, 'h', 'e', 'l', 'l', 'o'};
byte[] cheatNul = new byte[]{0x02, 0x06, 'a', 'b', 0, 'c', 'd', 'e'};
byte[] hashReq = new byte[17]; hashReq[0] = 0x05; System.arraycopy(bytes(new Random(6200), 16), 0, hashReq, 1, 16);
for (byte[] plain : new byte[][]{moduleUse, cheat, cheatNul, hashReq}) {
    byte[] enc = serverCrypt.cryptToByteArray(plain);
    scala.Tuple2 res = warden.handle(new wowchat.common.Packet(0x2E6, Unpooled.wrappedBuffer(enc)));
    scala.Option reply = (scala.Option) res._2();
    String replyHex = reply.isDefined() ? q(hex(ByteBufUtil.getBytes((ByteBuf) reply.get()))) : "null";
    steps.add("{\"plain\":" + q(hex(plain)) + ",\"encrypted\":" + q(hex(enc)) + ",\"id\":" + res._1() + ",\"reply\":" + replyHex + "}");
}
write("warden", "[{\"session_key\":" + q(hex(wardenKey)) + ",\"steps\":" + arr(steps) + "}]");

// ---- Warden MoP: same steps, 32-byte module name; each server body is `u32 LE length` + RC4 bytes
byte[] wardenKeyMop = bytes(new Random(6300), 40);
SHA1Randx serverSideMop = new SHA1Randx(wardenKeyMop);
serverSideMop.generate(16);
RC4 serverCryptMop = new RC4(serverSideMop.generate(16));
WardenHandlerMoP18414 wardenMop = new WardenHandlerMoP18414(wardenKeyMop);
List<String> stepsMop = new ArrayList<>();
byte[] moduleUseMop = new byte[1 + 32 + 16 + 4]; moduleUseMop[0] = 0x00;
System.arraycopy(bytes(new Random(6400), 48), 0, moduleUseMop, 1, 48);
moduleUseMop[49] = 0x10; moduleUseMop[50] = 0x27;
byte[] hashReqMop = new byte[17]; hashReqMop[0] = 0x05; System.arraycopy(bytes(new Random(6500), 16), 0, hashReqMop, 1, 16);
for (byte[] plain : new byte[][]{moduleUseMop, cheat, cheatNul, hashReqMop}) {
    byte[] enc = serverCryptMop.cryptToByteArray(plain);
    ByteBuf body = Unpooled.buffer(); body.writeIntLE(enc.length); body.writeBytes(enc);
    byte[] bodyBytes = ByteBufUtil.getBytes(body);
    scala.Tuple2 res = wardenMop.handle(new wowchat.common.Packet(0x0C0A, Unpooled.wrappedBuffer(bodyBytes)));
    scala.Option reply = (scala.Option) res._2();
    String replyHex = reply.isDefined() ? q(hex(ByteBufUtil.getBytes((ByteBuf) reply.get()))) : "null";
    stepsMop.add("{\"plain\":" + q(hex(plain)) + ",\"encrypted\":" + q(hex(bodyBytes)) + ",\"id\":" + res._1() + ",\"reply\":" + replyHex + "}");
}
write("warden_mop", "[{\"session_key\":" + q(hex(wardenKeyMop)) + ",\"steps\":" + arr(stepsMop) + "}]");

// ---- World packets per expansion. The Scala bot fixes its expansion once per JVM (lazy vals in
// WowChatConfig and ChatEvents), so each expansion runs in its own jshell: gen_expansion.jsh.
for (String exp : new String[]{"vanilla", "tbc", "cata", "mop"}) {
    Path log = Paths.get("target/kat/gen-" + exp + ".log");
    Process child = new ProcessBuilder(Paths.get(System.getProperty("java.home"), "bin", "jshell").toString(),
        "-J-Duser.language=en", "-R-Duser.language=en", "-R-Dkat.exp=" + exp, "--class-path", "target/kat/wowchat.jar", "tools/kat/gen_expansion.jsh")
        .redirectErrorStream(true).redirectOutput(log.toFile()).start();
    int code = child.waitFor();
    String out = Files.readString(log);
    System.out.println(out.lines().filter(l -> l.startsWith("wrote ") || l.startsWith("KAT ") || l.startsWith("Error") || l.contains("Exception")).collect(java.util.stream.Collectors.joining("\n")));
    System.out.println("expansion " + exp + ": exit " + code);
}

/exit
