// World-packet vectors for one expansion, computed by the Scala handlers. Started by gen.jsh once per
// expansion (-R-Dkat.exp=vanilla|tbc|cata|mop) because Scala fixes the expansion once per JVM.
import java.nio.file.*;
import java.util.*;
import io.netty.buffer.*;
import io.netty.channel.embedded.EmbeddedChannel;
import wowchat.common.*;
import wowchat.game.*;
import wowchat.commands.WhoResponse;
import static scala.collection.JavaConverters.*;

String EXP = System.getProperty("kat.exp");
String VERSION = switch (EXP) { case "vanilla" -> "1.12.1"; case "tbc" -> "2.4.3"; case "cata" -> "4.3.4"; case "mop" -> "5.4.8"; default -> throw new IllegalArgumentException("kat.exp=" + EXP); };
int EXP_INDEX = List.of("vanilla", "tbc", "cata", "mop").indexOf(EXP);
boolean BITS = EXP.equals("cata") || EXP.equals("mop");

String hex(byte[] b) { StringBuilder s = new StringBuilder(); for (byte x : b) s.append(String.format("%02x", x & 0xFF)); return s.toString(); }
byte[] bytes(Random r, int n) { byte[] b = new byte[n]; r.nextBytes(b); return b; }
byte[] be32(int v) { return new byte[]{(byte) (v >>> 24), (byte) (v >>> 16), (byte) (v >>> 8), (byte) v}; }
byte[] utf8(String s) { return s.getBytes(java.nio.charset.StandardCharsets.UTF_8); }
byte[] le64(long v) { byte[] b = new byte[8]; for (int i = 0; i < 8; i++) b[i] = (byte) (v >>> (8 * i)); return b; }
byte[] get(ByteBuf b) { return ByteBufUtil.getBytes(b); }
String q(String s) {
    StringBuilder o = new StringBuilder("\"");
    for (char c : s.toCharArray()) {
        if (c == '"' || c == '\\') o.append('\\').append(c);
        else if (c < 0x20) o.append(String.format("\\u%04x", (int) c));
        else o.append(c);
    }
    return o.append('"').toString();
}
String arr(List<String> items) { return "[" + String.join(",", items) + "]"; }
String obj(String... kv) {
    List<String> parts = new ArrayList<>();
    for (int i = 0; i < kv.length; i += 2) parts.add(q(kv[i]) + ":" + kv[i + 1]);
    return "{" + String.join(",", parts) + "}";
}
String n(long v) { return Long.toString(v); }
String u64(long v) { return Long.toUnsignedString(v); }
String u32(int v) { return Integer.toUnsignedString(v); }
String u8(byte b) { return Integer.toString(b & 0xFF); }
String optS(scala.Option<String> o) { return o.isDefined() ? q(o.get()) : "null"; }
String strs(List<String> l) { List<String> o = new ArrayList<>(); for (String s : l) o.add(q(s)); return arr(o); }
void write(String name, String json) throws Exception {
    Path p = Paths.get("tests/fixtures/kat/" + name + ".json");
    Files.writeString(p, json + "\n");
    System.out.println("wrote " + p);
}

// ---- Config loaded the way the bot loads it (HOCON through WowChatConfig), then set on Global
WowChatConfig loadConfig(String account) throws Exception {
    Path p = Paths.get("target/kat/" + EXP + "-" + account + ".conf");
    Files.writeString(p, "discord { token = \"kat\" }\nwow {\n  version = \"" + VERSION + "\"\n  realmlist = \"127.0.0.1\"\n"
        + "  realm = \"KatRealm\"\n  account = \"" + account + "\"\n  password = \"x\"\n  character = \"Testbot\"\n}\nchat { channels = [] }\n");
    WowChatConfig c = WowChatConfig$.MODULE$.apply(p.toString());
    Global$.MODULE$.config_$eq(c);
    return c;
}

// ---- Handlers that record what the Scala code hands to handleGuildEvent / handleAchievementEvent
class Cap {
    static int hits = 0; static byte ev = 0; static List<String> msgs = null;
    static int achHits = 0; static long achGuid = 0; static int achId = 0;
    static void reset() { hits = 0; msgs = null; achHits = 0; }
    static void event(byte e, scala.collection.Seq<String> m) { hits++; ev = e; msgs = new ArrayList<>(scala.collection.JavaConverters.seqAsJavaList(m)); }
    static void ach(long g, int id) { achHits++; achGuid = g; achId = id; }
}
CommonConnectionCallback CB = new CommonConnectionCallback() {};
class CapVanilla extends GamePacketHandler {
    CapVanilla(int realmId, byte[] k) { super(realmId, "KatRealm", k, CB); }
    @Override public void handleGuildEvent(byte e, scala.collection.Seq<String> m) { Cap.event(e, m); }
}
class CapTBC extends GamePacketHandlerTBC {
    CapTBC(int realmId, byte[] k) { super(realmId, "KatRealm", k, CB); }
    @Override public void handleGuildEvent(byte e, scala.collection.Seq<String> m) { Cap.event(e, m); }
}
class CapCata extends GamePacketHandlerCataclysm15595 {
    CapCata(int realmId, byte[] k) { super(realmId, "KatRealm", k, CB); }
    @Override public void handleGuildEvent(byte e, scala.collection.Seq<String> m) { Cap.event(e, m); }
    @Override public void handleAchievementEvent(long g, int id) { Cap.ach(g, id); }
}
class CapMoP extends GamePacketHandlerMoP18414 {
    CapMoP(int realmId, byte[] k) { super(realmId, "KatRealm", k, CB); }
    @Override public void handleGuildEvent(byte e, scala.collection.Seq<String> m) { Cap.event(e, m); }
    @Override public void handleAchievementEvent(long g, int id) { Cap.ach(g, id); }
}
GamePacketHandler newHandler(int realmId, byte[] key) {
    return switch (EXP) {
        case "vanilla" -> new CapVanilla(realmId, key);
        case "tbc" -> new CapTBC(realmId, key);
        case "cata" -> new CapCata(realmId, key);
        default -> new CapMoP(realmId, key);
    };
}
GameHeaderCrypt newCrypt() {
    return switch (EXP) {
        case "vanilla" -> new GameHeaderCrypt();
        case "tbc" -> new GameHeaderCryptTBC();
        case "cata" -> new GameHeaderCryptWotLK();
        default -> new GameHeaderCryptMoP();
    };
}

// ---- Bit writer: the Scala Cata handler's own writeBit/writeBits/writeXorByte/flushBits
GamePacketHandlerCataclysm15595 W = BITS ? new GamePacketHandlerCataclysm15595(1, "KatRealm", new byte[40], CB) : null;
void bit(ByteBuf b, int v) { W.writeBit(b, v); }
void bits(ByteBuf b, int v, int count) { W.writeBits(b, v, count); }
void flush(ByteBuf b) { W.flushBits(b); }
void bseq(ByteBuf b, byte[] g, int... idx) { for (int i : idx) W.writeBit(b, g[i]); }
void xseq(ByteBuf b, byte[] g, int... idx) { for (int i : idx) W.writeXorByte(b, g[i]); }
void cstr(ByteBuf b, String s) { b.writeBytes(utf8(s)); b.writeByte(0); }

// ---- Auth session: the handler answers an SMSG_AUTH_CHALLENGE in an EmbeddedChannel. The client
// seed comes from scala.util.Random, which is seeded here; client_seed = new java.util.Random(seed).nextInt().
List<String> auth = new ArrayList<>();
String[] accounts = {"testbot", "sixteencharsname"};
for (int i = 0; i < 2; i++) {
    WowChatConfig cfg = loadConfig(accounts[i]);
    byte[] sessionKey = bytes(new Random(7000 + EXP_INDEX * 10 + i), 40);
    int realmId = 1 + i * 6;
    int serverSeed = new Random(7200 + EXP_INDEX * 10 + i).nextInt();
    ByteBuf ch = Unpooled.buffer();
    switch (EXP) {
        case "cata" -> { ch.writeBytes(bytes(new Random(7300 + i), 32)); ch.writeBytes(be32(serverSeed)); ch.writeByte(1); }
        case "mop" -> { ch.writeBytes(bytes(new Random(7400 + i), 35)); ch.writeBytes(be32(serverSeed)); }
        default -> ch.writeBytes(be32(serverSeed));
    }
    byte[] challenge = get(ch);
    long randomSeed = 9000 + i;
    int clientSeed = new Random(randomSeed).nextInt();
    GamePacketHandler h = newHandler(realmId, sessionKey);
    EmbeddedChannel channel = new EmbeddedChannel(h);
    channel.attr(h.CRYPT()).set(newCrypt());
    scala.util.Random$.MODULE$.setSeed(randomSeed);
    channel.writeInbound(new Packet(h.SMSG_AUTH_CHALLENGE(), Unpooled.wrappedBuffer(challenge)));
    Packet out = (Packet) channel.readOutbound();
    byte[] body = get(out.byteBuf());
    if (Collections.indexOfSubList(Arrays.asList(hex(body).split("(?<=\\G..)")), Arrays.asList(hex(be32(clientSeed)).split("(?<=\\G..)"))) < 0)
        throw new IllegalStateException("client seed not found in auth session body");
    h.executorService().shutdownNow();
    auth.add(obj("account", q(new String(cfg.wow().account(), "UTF-8")), "build", n(WowChatConfig$.MODULE$.getGameBuild()),
        "realm_id", n(realmId), "session_key", q(hex(sessionKey)), "challenge_opcode", n(h.SMSG_AUTH_CHALLENGE()),
        "challenge", q(hex(challenge)), "server_seed", u32(serverSeed), "random_seed", n(randomSeed),
        "client_seed", u32(clientSeed), "addon_info", q(hex(h.addonInfo())), "opcode", n(out.id()), "body", q(hex(body))));
}
write("auth_session_" + EXP, arr(auth));

// ---- Packets: one handler in an EmbeddedChannel for builders, parse methods called directly
loadConfig("testbot");
GamePacketHandler h = newHandler(1, bytes(new Random(7500 + EXP_INDEX), 40));
EmbeddedChannel channel = new EmbeddedChannel(h);
var CE = h.ChatEvents();
var GE = h.GuildEvents();
long SELF = 0x0100000000A1B201L;
long GUILD = 0x1F00000000000005L;
byte LANG = 7;
h.selfCharacterId_$eq(new scala.Some<Object>(SELF));
h.languageId_$eq(LANG);
h.guildGuid_$eq(GUILD);

List<String> builds = new ArrayList<>();
String build(String name, String args, int opcode, byte[] body) {
    return obj("name", q(name), "args", args, "opcode", n(opcode), "body", q(hex(body)));
}
Packet sent() {
    Object o = channel.readOutbound();
    if (o == null) throw new IllegalStateException("handler sent nothing");
    return (Packet) o;
}

ByteBuf pl = Unpooled.buffer(); h.writePlayerLogin(pl);
builds.add(build("player_login", obj("guid", u64(SELF)), h.CMSG_PLAYER_LOGIN(), get(pl)));
for (Object[] c : new Object[][]{{0, "Kat"}, {2, "Trade - City"}}) {
    ByteBuf jc = Unpooled.buffer(); h.writeJoinChannel(jc, (Integer) c[0], utf8((String) c[1]));
    builds.add(build("join_channel", obj("id", n((Integer) c[0]), "name", q((String) c[1])), h.CMSG_JOIN_CHANNEL(), get(jc)));
}
String MSG = "Hello from Discord: héllo wörld";
Object[][] chatTypes = {{"say", CE.CHAT_MSG_SAY(), null}, {"guild", CE.CHAT_MSG_GUILD(), null}, {"officer", CE.CHAT_MSG_OFFICER(), null},
    {"yell", CE.CHAT_MSG_YELL(), null}, {"emote", CE.CHAT_MSG_EMOTE(), null}, {"whisper", CE.CHAT_MSG_WHISPER(), "Somebody"},
    {"channel", CE.CHAT_MSG_CHANNEL(), "Kat"}, {"system", CE.CHAT_MSG_SYSTEM(), null}};
for (Object[] t : chatTypes) {
    byte tp = (Byte) t[1];
    String target = (String) t[2];
    String args = obj("tp", u8(tp), "lang", u8(LANG), "message", q(MSG), "target", target == null ? "null" : q(target));
    try {
        h.sendMessageToWow(tp, MSG, scala.Option.apply(target));
        Packet p = sent();
        builds.add(build("chat_" + t[0], args, p.id(), get(p.byteBuf())));
    } catch (UnsupportedOperationException e) {
        builds.add(obj("name", q("chat_" + t[0]), "args", args, "opcode", "null", "body", "null", "error", q(e.getMessage())));
    }
}
for (long g : new long[]{0x0000000000002F4AL, 0x8877665544332211L}) {
    h.sendNameQuery(g);
    Packet p = sent();
    builds.add(build("name_query", obj("guid", u64(g)), p.id(), get(p.byteBuf())));
}
for (String who : new String[]{"Testbot", "Ünïcode"}) {
    h.handleWho(new scala.Some<String>(who));
    Packet p = sent();
    builds.add(build("who", obj("name", q(who)), p.id(), get(p.byteBuf())));
}
h.queryGuildName();
Packet gq = sent();
builds.add(build("guild_query", obj("guild_guid", u64(GUILD), "self_guid", u64(SELF)), gq.id(), get(gq.byteBuf())));
Packet gr = h.buildGuildRosterPacket();
builds.add(build("guild_roster", "{}", gr.id(), get(gr.byteBuf())));
if (BITS) {
    int wc = ((GamePacketHandlerCataclysm15595) h).WOW_CONNECTION();
    channel.writeInbound(new Packet(wc, Unpooled.wrappedBuffer(utf8("WORLD OF WARCRAFT CONNECTION - SERVER TO CLIENT\0"))));
    Packet p = sent();
    builds.add(build("wow_connection", "{}", p.id(), get(p.byteBuf())));
}

// ---- Parse vectors
List<String> parses = new ArrayList<>();
void parse(String name, String label, int opcode, byte[] body, String input, String result) {
    parses.add(obj("name", q(name), "case", q(label), "opcode", n(opcode), "body", q(hex(body)), "input", input, "result", result));
}
Packet pk(int opcode, byte[] body) { return new Packet(opcode, Unpooled.wrappedBuffer(body)); }
void full(Packet p, String what) {
    if (p.byteBuf().readableBytes() != 0) throw new IllegalStateException(what + ": " + p.byteBuf().readableBytes() + " bytes left unread");
}

// auth response
List<Object[]> authResponses = new ArrayList<>();
switch (EXP) {
    case "cata" -> {
        byte[] a = new byte[17]; a[16] = 0x0C; authResponses.add(new Object[]{"long", a});
        authResponses.add(new Object[]{"short", new byte[]{0, 0x0C}});
        authResponses.add(new Object[]{"too_short", new byte[]{0x0C}});
    }
    case "mop" -> {
        authResponses.add(new Object[]{"ok", new byte[]{(byte) 0x80, 0, 0, 0}});
        authResponses.add(new Object[]{"failed", new byte[]{0x00, 0, 0, 0}});
    }
    default -> {
        authResponses.add(new Object[]{"ok", new byte[]{0x0C}});
        authResponses.add(new Object[]{"failed", new byte[]{0x0D}});
    }
}
for (Object[] a : authResponses) {
    byte code = h.parseAuthResponse(pk(h.SMSG_AUTH_RESPONSE(), (byte[]) a[1]));
    parse("auth_response", (String) a[0], h.SMSG_AUTH_RESPONSE(), (byte[]) a[1], "{}", obj("code", u8(code)));
}

// char enum: characters are {name, guid, guildGuid, race, class}
record Chr(String name, long guid, long guild, int race, int cls) {}
byte[] charEnum(List<Chr> chars) {
    ByteBuf b = Unpooled.buffer();
    switch (EXP) {
        case "vanilla", "tbc" -> {
            b.writeByte(chars.size());
            for (Chr c : chars) {
                b.writeLongLE(c.guid()); cstr(b, c.name()); b.writeByte(c.race()); b.writeByte(c.cls());
                b.writeZero(6); b.writeByte(60); b.writeIntLE(1519); b.writeIntLE(0); b.writeZero(12);
                b.writeIntLE((int) c.guild());
                b.writeIntLE(0); b.writeByte(0); b.writeZero(12);
                b.writeZero(EXP.equals("vanilla") ? 19 * 5 + 5 : 19 * 9 + 9);
            }
        }
        case "cata" -> {
            bits(b, 0, 24); bits(b, chars.size(), 17);
            for (Chr c : chars) {
                byte[] G = le64(c.guid()), U = le64(c.guild());
                bseq(b, G, 3); bseq(b, U, 1, 7, 2); bits(b, utf8(c.name()).length, 7); bseq(b, G, 4, 7); bseq(b, U, 3);
                bseq(b, G, 5); bseq(b, U, 6); bseq(b, G, 1); bseq(b, U, 5, 4); bit(b, 0); bseq(b, G, 0, 2, 6); bseq(b, U, 0);
            }
            flush(b);
            for (Chr c : chars) {
                byte[] G = le64(c.guid()), U = le64(c.guild());
                b.writeByte(c.cls()); b.writeZero(207); b.writeIntLE(0); xseq(b, U, 2); b.writeZero(2); xseq(b, U, 3);
                b.writeZero(9); xseq(b, G, 4); b.writeIntLE(0); xseq(b, U, 5); b.writeZero(4); xseq(b, U, 6); b.writeZero(4);
                xseq(b, G, 3); b.writeZero(9); xseq(b, G, 7); b.writeZero(1); b.writeBytes(utf8(c.name())); b.writeZero(1);
                xseq(b, G, 0, 2); xseq(b, U, 1, 7); b.writeZero(5); b.writeByte(c.race()); b.writeByte(85);
                xseq(b, G, 6); xseq(b, U, 4, 0); xseq(b, G, 5, 1); b.writeIntLE(1519);
            }
        }
        default -> {
            bits(b, 0, 21); bits(b, chars.size(), 16);
            for (Chr c : chars) {
                byte[] G = le64(c.guid()), U = le64(c.guild());
                bseq(b, U, 4); bseq(b, G, 0); bseq(b, U, 3); bseq(b, G, 3, 7); bits(b, 0, 2); bseq(b, G, 6); bseq(b, U, 6);
                bits(b, utf8(c.name()).length, 6); bseq(b, G, 1); bseq(b, U, 1, 0); bseq(b, G, 4); bseq(b, U, 7);
                bseq(b, G, 2, 5); bseq(b, U, 2, 5);
            }
            bit(b, 1);
            flush(b);
            for (Chr c : chars) {
                byte[] G = le64(c.guid()), U = le64(c.guild());
                b.writeZero(4); xseq(b, G, 1); b.writeZero(2); xseq(b, U, 2, 0, 6); b.writeBytes(utf8(c.name())); xseq(b, U, 3);
                b.writeZero(10); xseq(b, U, 5); b.writeZero(207); b.writeZero(4); xseq(b, G, 3, 5); b.writeZero(4); xseq(b, U, 4);
                b.writeIntLE(0); b.writeByte(c.race()); b.writeZero(1); xseq(b, U, 1); b.writeByte(90); xseq(b, G, 0, 2);
                b.writeZero(3); b.writeZero(4); xseq(b, G, 4, 7); b.writeZero(12); xseq(b, G, 6); b.writeZero(8); xseq(b, U, 7);
                b.writeZero(4);
            }
        }
    }
    return get(b);
}
long GUILD_CE = BITS ? GUILD : 5;
Chr ALT = new Chr("Altchar", 0x0000000000002F4AL, 0, 2, 1);
Chr ME = new Chr("Testbot", SELF, GUILD_CE, 1, 8);
for (Object[] c : new Object[][]{{"found", List.of(ALT, ME)}, {"not_found", List.of(ALT)}}) {
    @SuppressWarnings("unchecked") List<Chr> chars = (List<Chr>) c[1];
    byte[] body = charEnum(chars);
    scala.Option<CharEnumMessage> r = h.parseCharEnum(pk(h.SMSG_CHAR_ENUM(), body));
    List<String> in = new ArrayList<>();
    for (Chr x : chars) in.add(obj("name", q(x.name()), "guid", u64(x.guid()), "guild_guid", u64(x.guild()), "race", n(x.race()), "class", n(x.cls())));
    parse("char_enum", (String) c[0], h.SMSG_CHAR_ENUM(), body, obj("character", q("Testbot"), "characters", arr(in)),
        r.isDefined() ? obj("name", q(r.get().name()), "guid", u64(r.get().guid()), "race", u8(r.get().race()), "guild_guid", u64(r.get().guildGuid())) : "null");
}

// chat: the routes Discord would have registered
Global$.MODULE$.wowToDiscord().clear();
for (Object[] route : new Object[][]{{CE.CHAT_MSG_GUILD(), null}, {CE.CHAT_MSG_SAY(), null}, {CE.CHAT_MSG_CHANNEL(), "world"}, {CE.CHAT_MSG_SYSTEM(), null}}) {
    Global$.MODULE$.wowToDiscord().put(new scala.Tuple2<Object, scala.Option<String>>(route[0], scala.Option.apply((String) route[1])), new scala.collection.mutable.HashSet<>());
}
String routes = arr(List.of(obj("tp", u8(CE.CHAT_MSG_GUILD()), "channel", "null"), obj("tp", u8(CE.CHAT_MSG_SAY()), "channel", "null"),
    obj("tp", u8(CE.CHAT_MSG_CHANNEL()), "channel", q("world")), obj("tp", u8(CE.CHAT_MSG_SYSTEM()), "channel", "null")));
record Chat(String label, boolean gm, byte tp, int lang, long sender, String channel, String text, Integer achievement) {}
byte[] chatBody(Chat c) {
    ByteBuf b = Unpooled.buffer();
    byte[] t = utf8(c.text());
    switch (EXP) {
        case "vanilla" -> {
            b.writeByte(c.tp()); b.writeIntLE(c.lang());
            if (c.channel() != null) { cstr(b, c.channel()); b.writeIntLE(0); }
            b.writeLongLE(c.sender());
            if (c.tp() == CE.CHAT_MSG_SAY() || c.tp() == CE.CHAT_MSG_YELL()) b.writeLongLE(c.sender());
            b.writeIntLE(t.length + 1); b.writeBytes(t); b.writeByte(0); b.writeByte(0);
        }
        case "tbc", "cata" -> {
            b.writeByte(c.tp()); b.writeIntLE(c.lang()); b.writeLongLE(c.sender()); b.writeIntLE(0);
            if (c.gm() && EXP.equals("cata")) { b.writeIntLE(7); cstr(b, "GmName"); }
            if (c.channel() != null) cstr(b, c.channel());
            b.writeLongLE(c.sender());
            b.writeIntLE(t.length + 1); b.writeBytes(t); b.writeByte(0); b.writeByte(0);
            if (c.achievement() != null) b.writeIntLE(c.achievement());
        }
        default -> {
            byte[] G = le64(c.sender()), U = le64(GUILD), P = new byte[8], R = new byte[8];
            boolean hasText = !c.text().isEmpty(), realm = true, tag = c.label().equals("guild");
            String prefix = c.label().equals("addon") ? "KatAddon" : null;
            Integer receiverLen = c.channel() != null ? 5 : null;
            bit(b, 0); bit(b, 0); bits(b, 7, 11); bit(b, 0); bit(b, c.channel() != null ? 0 : 1); bit(b, 0); bit(b, 0);
            bit(b, tag ? 0 : 1); bit(b, realm ? 0 : 1); bseq(b, P, 0, 1, 5, 4, 3, 2, 6, 7);
            if (tag) bits(b, 0x20, 9);
            bit(b, 0); bseq(b, R, 7, 6, 1, 4, 0, 2, 3, 5); bit(b, 0); bit(b, 0); bit(b, prefix != null ? 0 : 1);
            bseq(b, G, 0, 3, 7, 2, 1, 5, 4, 6); bit(b, c.achievement() != null ? 0 : 1); bit(b, hasText ? 0 : 1);
            if (c.channel() != null) bits(b, utf8(c.channel()).length, 7);
            if (hasText) bits(b, t.length, 12);
            if (!hasText) { flush(b); return get(b); }
            bit(b, receiverLen != null ? 0 : 1);
            if (prefix != null) bits(b, utf8(prefix).length, 5);
            bit(b, 0);
            if (receiverLen != null) bits(b, receiverLen, 11);
            bit(b, 0); bseq(b, U, 2, 5, 7, 4, 0, 1, 3, 6); flush(b);
            xseq(b, U, 4, 5, 7, 3, 2, 6, 0, 1);
            if (c.channel() != null) b.writeBytes(utf8(c.channel()));
            if (prefix != null) b.writeBytes(utf8(prefix));
            xseq(b, G, 4, 7, 1, 5, 0, 6, 2, 3); b.writeByte(c.tp());
            if (c.achievement() != null) b.writeIntLE(c.achievement());
            xseq(b, P, 1, 3, 4, 6, 0, 2, 5, 7); xseq(b, R, 4, 7, 1, 5, 0, 6, 2, 3);
            b.writeByte(c.lang()); b.writeIntLE(1); b.writeBytes(t);
        }
    }
    return get(b);
}
long OTHER = 0x8877665544332211L;
List<Chat> chats = new ArrayList<>(List.of(
    new Chat("guild", false, CE.CHAT_MSG_GUILD(), 7, OTHER, null, "Hello guild: héllo", null),
    new Chat("channel", false, CE.CHAT_MSG_CHANNEL(), 1, OTHER, "World", "Hello world", null),
    new Chat("say", false, CE.CHAT_MSG_SAY(), 7, OTHER, null, "Hello say", null),
    new Chat("unrouted", false, CE.CHAT_MSG_OFFICER(), 7, OTHER, null, "Not routed", null),
    new Chat("self", false, CE.CHAT_MSG_GUILD(), 7, SELF, null, "From myself", null),
    new Chat("addon", false, CE.CHAT_MSG_GUILD(), -1, OTHER, null, "addon data", null)));
if (!EXP.equals("vanilla") && !EXP.equals("mop")) chats.add(new Chat("gm", true, CE.CHAT_MSG_GUILD(), 7, OTHER, null, "GM says hi", null));
if (BITS) chats.add(new Chat("achievement", false, CE.CHAT_MSG_GUILD_ACHIEVEMENT(), 7, OTHER, null, "%s has earned the achievement $a!", 4784));
if (EXP.equals("mop")) chats.add(new Chat("empty", false, CE.CHAT_MSG_GUILD(), 7, OTHER, null, "", null));
for (Chat c : chats) {
    byte[] body = chatBody(c);
    int op = c.gm() ? ((GamePacketHandlerTBC) h).SMSG_GM_MESSAGECHAT() : h.SMSG_MESSAGECHAT();
    Cap.reset();
    scala.Option<ChatMessage> r = h.parseChatMessage(pk(op, body));
    String result = "null";
    if (r.isDefined()) {
        ChatMessage m = r.get();
        result = obj("kind", q("message"), "guid", u64(m.guid()), "tp", u8(m.tp()), "message", q(m.message()), "channel", optS(m.channel()));
    } else if (Cap.achHits > 0) {
        result = obj("kind", q("achievement"), "guid", u64(Cap.achGuid), "id", n(Cap.achId));
    }
    parse("chat", c.label(), op, body, obj("self_guid", u64(SELF), "routes", routes, "lang", n(c.lang())), result);
}

// name query
for (Object[] nq : new Object[][]{{"known", true}, {"unknown", false}}) {
    boolean known = (Boolean) nq[1];
    if (!known && (EXP.equals("vanilla") || EXP.equals("tbc"))) continue;
    long g = 0x8877665544332211L;
    ByteBuf b = Unpooled.buffer();
    switch (EXP) {
        case "vanilla", "tbc" -> { b.writeLongLE(g); cstr(b, "Somebody"); cstr(b, ""); b.writeIntLE(1); b.writeIntLE(0); b.writeIntLE(8); }
        case "cata" -> {
            b.writeByte(0xFF); b.writeBytes(le64(g)); b.writeByte(known ? 0 : 1);
            if (known) { cstr(b, "Somebody"); cstr(b, ""); b.writeByte(1); b.writeByte(0); b.writeByte(8); }
        }
        default -> {
            byte[] G = le64(g), G2 = le64(0x0102030405060708L), G3 = le64(0x00000000000A000BL);
            bseq(b, G, 3, 6, 7, 2, 5, 4, 0, 1); xseq(b, G, 5, 4, 7, 6, 1, 2); bit(b, known ? 0 : 1); flush(b);
            if (known) { b.writeZero(8); b.writeByte(8); b.writeByte(1); b.writeByte(90); b.writeByte(0); }
            xseq(b, G, 0, 3);
            if (known) {
                bseq(b, G2, 2, 7); bseq(b, G3, 7, 2, 0); bit(b, 0); bseq(b, G2, 4); bseq(b, G3, 5); bseq(b, G2, 1, 3, 0);
                bits(b, 0, 35); bseq(b, G3, 6, 3); bseq(b, G2, 5); bseq(b, G3, 1, 4); bits(b, utf8("Somebody").length, 6);
                bseq(b, G2, 6); flush(b); xseq(b, G3, 6, 0); b.writeBytes(utf8("Somebody"));
            }
        }
    }
    byte[] body = get(b);
    Packet p = pk(h.SMSG_NAME_QUERY(), body);
    NameQueryMessage r = h.parseNameQuery(p);
    if (EXP.equals("mop")) full(p, "name_query");
    parse("name_query", (String) nq[0], h.SMSG_NAME_QUERY(), body, "{}", obj("guid", u64(r.guid()), "name", q(r.name()), "char_class", u8(r.charClass())));
}

// who: entries are {name, guild, level, class, race, gender, zone}
record Who(String name, String guild, int level, int cls, int race, int gender, int zone) {}
byte[] whoBody(List<Who> ws) {
    ByteBuf b = Unpooled.buffer();
    if (!EXP.equals("mop")) {
        b.writeIntLE(ws.size()); b.writeIntLE(ws.size());
        for (Who w : ws) {
            cstr(b, w.name()); cstr(b, w.guild()); b.writeIntLE(w.level()); b.writeIntLE(w.cls()); b.writeIntLE(w.race());
            if (!EXP.equals("vanilla")) b.writeByte(w.gender());
            b.writeIntLE(w.zone());
        }
        return get(b);
    }
    bits(b, ws.size(), 6);
    long[][] ids = new long[ws.size()][];
    for (int i = 0; i < ws.size(); i++) ids[i] = new long[]{0x0000000000BEEF01L + i, 0x0700000000C0FFEEL + i, w0(ws.get(i)) ? 0 : 0x1F00000000000005L};
    for (int i = 0; i < ws.size(); i++) {
        Who w = ws.get(i);
        byte[] A = le64(ids[i][0]), P = le64(ids[i][1]), U = le64(ids[i][2]);
        bseq(b, A, 2); bseq(b, P, 2); bseq(b, A, 7); bseq(b, U, 5); bits(b, utf8(w.guild()).length, 7); bseq(b, A, 1, 5);
        bseq(b, U, 7); bseq(b, P, 5); bit(b, 0); bseq(b, U, 1); bseq(b, P, 6); bseq(b, U, 2); bseq(b, P, 4); bseq(b, U, 0, 3);
        bseq(b, A, 6); bit(b, 0); bseq(b, P, 1); bseq(b, U, 4); bseq(b, A, 0); bits(b, 0, 35); bseq(b, P, 3); bseq(b, U, 6);
        bseq(b, P, 0); bseq(b, A, 4, 3); bseq(b, P, 7); bits(b, utf8(w.name()).length, 6);
    }
    flush(b);
    for (int i = 0; i < ws.size(); i++) {
        Who w = ws.get(i);
        byte[] A = le64(ids[i][0]), P = le64(ids[i][1]), U = le64(ids[i][2]);
        xseq(b, P, 1); b.writeIntLE(1); xseq(b, P, 7); b.writeIntLE(1); xseq(b, P, 4); b.writeBytes(utf8(w.name()));
        xseq(b, U, 1); xseq(b, P, 0); xseq(b, U, 2, 0, 4); xseq(b, P, 3); xseq(b, U, 6); b.writeIntLE(0);
        b.writeBytes(utf8(w.guild())); xseq(b, U, 3); xseq(b, A, 4); b.writeByte(w.cls()); xseq(b, A, 7); xseq(b, P, 6, 2);
        xseq(b, A, 2, 3); b.writeByte(w.race()); xseq(b, U, 7); xseq(b, A, 1, 5, 6); xseq(b, P, 5); xseq(b, A, 0);
        b.writeByte(w.gender()); xseq(b, U, 5); b.writeByte(w.level()); b.writeIntLE(w.zone());
    }
    return get(b);
}
boolean w0(Who w) { return w.guild().isEmpty(); }
List<Who> whoList = List.of(new Who("Testbot", "Kat Guild", 60, 8, 1, 0, 1519), new Who("Loner", "", 12, 10, 2, 1, 99999));
for (Object[] wc : new Object[][]{{"two", whoList}, {"empty", List.<Who>of()}}) {
    @SuppressWarnings("unchecked") List<Who> ws = (List<Who>) wc[1];
    byte[] body = whoBody(ws);
    Packet p = pk(h.SMSG_WHO(), body);
    List<WhoResponse> r = seqAsJavaList(h.parseWhoResponse(p));
    full(p, "who");
    List<String> in = new ArrayList<>(), out = new ArrayList<>();
    for (Who w : ws) in.add(obj("name", q(w.name()), "guild", q(w.guild()), "level", n(w.level()), "class", n(w.cls()), "race", n(w.race()), "gender", n(w.gender()), "zone", n(w.zone())));
    for (WhoResponse x : r) out.add(obj("player_name", q(x.playerName()), "guild_name", q(x.guildName()), "lvl", n(x.lvl()), "cls", q(x.cls()),
        "race", q(x.race()), "gender", optS(x.gender()), "zone", q(x.zone())));
    parse("who", (String) wc[0], h.SMSG_WHO(), body, obj("entries", arr(in)), obj("entries", arr(out)));
}

// guild query
String[] RANKS = {"Guild Master", "Officer", "Veteran", "Member", "Initiate", "", "", "", "", ""};
ByteBuf gqb = Unpooled.buffer();
if (EXP.equals("mop")) {
    byte[] U = le64(GUILD);
    int[] rankIds = {0, 1, 2, 3, 4};
    bseq(gqb, U, 5); bit(gqb, 0); bits(gqb, rankIds.length, 21); bits(gqb, 0, 4);
    for (int i = 0; i < rankIds.length; i++) bits(gqb, utf8(RANKS[i]).length, 7);
    bits(gqb, 0, 4); bits(gqb, utf8("Kat Guild").length, 7); bseq(gqb, U, 3, 7, 2, 1, 0, 4, 6); flush(gqb);
    gqb.writeZero(8); xseq(gqb, U, 2, 7); gqb.writeZero(8);
    for (int i = 0; i < rankIds.length; i++) { gqb.writeIntLE(i); gqb.writeIntLE(rankIds[i]); gqb.writeBytes(utf8(RANKS[i])); }
    gqb.writeBytes(utf8("Kat Guild"));
} else {
    if (EXP.equals("cata")) gqb.writeLongLE(GUILD); else gqb.writeIntLE(5);
    cstr(gqb, "Kat Guild");
    for (String r : RANKS) cstr(gqb, r);
    gqb.writeZero(20);
}
byte[] gqBody = get(gqb);
GuildInfo gi = h.handleGuildQuery(pk(h.SMSG_GUILD_QUERY(), gqBody));
h.guildInfo_$eq(gi);
TreeMap<Integer, String> giRanks = new TreeMap<>();
for (Map.Entry<Object, String> e : mapAsJavaMap(gi.ranks()).entrySet()) giRanks.put((Integer) e.getKey(), e.getValue());
List<String> rankJson = new ArrayList<>();
for (Map.Entry<Integer, String> e : giRanks.entrySet()) rankJson.add(q(e.getKey().toString()) + ":" + q(e.getValue()));
parse("guild_query", "ranks", h.SMSG_GUILD_QUERY(), gqBody, "{}", obj("name", q(gi.name()), "ranks", "{" + String.join(",", rankJson) + "}"));

// guild roster: one online and one offline member
record Mem(long guid, String name, boolean online, int cls, int level, int zone, float lastLogoff, String pnote, String onote) {}
List<Mem> mems = List.of(new Mem(0x8877665544332211L, "Somebody", true, 8, 60, 1519, 0f, "Main tank", "@disc_user"),
    new Mem(0x0000000000002F4AL, "Altchar", false, 1, 12, 12, 1.5f, "", ""));
String MOTD = "Raid on Sunday!", GINFO = "Kat guild info";
ByteBuf rb = Unpooled.buffer();
switch (EXP) {
    case "vanilla", "tbc" -> {
        rb.writeIntLE(mems.size()); cstr(rb, MOTD); cstr(rb, GINFO); rb.writeIntLE(2);
        rb.writeZero(EXP.equals("vanilla") ? 2 * 4 : 2 * (8 + 48));
        for (Mem m : mems) {
            rb.writeLongLE(m.guid()); rb.writeBoolean(m.online()); cstr(rb, m.name()); rb.writeIntLE(1); rb.writeByte(m.level());
            rb.writeByte(m.cls());
            if (EXP.equals("tbc")) rb.writeByte(0);
            rb.writeIntLE(m.zone());
            if (!m.online()) rb.writeFloatLE(m.lastLogoff());
            cstr(rb, m.pnote()); cstr(rb, m.onote());
        }
    }
    case "cata" -> {
        bits(rb, utf8(MOTD).length, 11); bits(rb, mems.size(), 18);
        for (Mem m : mems) {
            byte[] G = le64(m.guid());
            bseq(rb, G, 3, 4); bits(rb, 0, 2); bits(rb, utf8(m.pnote()).length, 8); bits(rb, utf8(m.onote()).length, 8); bseq(rb, G, 0);
            bits(rb, utf8(m.name()).length, 7); bseq(rb, G, 1, 2, 6, 5, 7);
        }
        bits(rb, utf8(GINFO).length, 12); flush(rb);
        for (Mem m : mems) {
            byte[] G = le64(m.guid());
            rb.writeByte(m.cls()); rb.writeZero(4); xseq(rb, G, 0); rb.writeZero(40); xseq(rb, G, 2); rb.writeByte(m.online() ? 1 : 0);
            rb.writeIntLE(m.zone()); rb.writeZero(8); xseq(rb, G, 7); rb.writeZero(4); rb.writeBytes(utf8(m.pnote())); xseq(rb, G, 3);
            rb.writeByte(m.level()); rb.writeZero(4); xseq(rb, G, 5, 4); rb.writeZero(1); xseq(rb, G, 1); rb.writeFloatLE(m.lastLogoff());
            rb.writeBytes(utf8(m.onote())); xseq(rb, G, 6); rb.writeBytes(utf8(m.name()));
        }
        rb.writeBytes(utf8(GINFO)); rb.writeBytes(utf8(MOTD));
    }
    default -> {
        bits(rb, mems.size(), 17); bits(rb, utf8(MOTD).length, 10);
        for (Mem m : mems) {
            byte[] G = le64(m.guid());
            bits(rb, utf8(m.onote()).length, 8); bseq(rb, G, 5); bit(rb, 0); bits(rb, utf8(m.pnote()).length, 8); bseq(rb, G, 7, 0, 6);
            bits(rb, utf8(m.name()).length, 6); bit(rb, 0); bseq(rb, G, 3, 4, 1, 2);
        }
        bits(rb, utf8(GINFO).length, 11); flush(rb);
        for (Mem m : mems) {
            byte[] G = le64(m.guid());
            rb.writeByte(m.cls()); rb.writeZero(4); rb.writeBytes(utf8(m.name())); xseq(rb, G, 0); rb.writeZero(24); rb.writeByte(m.level());
            rb.writeByte(m.online() ? 1 : 0); rb.writeIntLE(m.zone()); rb.writeZero(4); xseq(rb, G, 3); rb.writeZero(8);
            rb.writeBytes(utf8(m.onote())); rb.writeFloatLE(m.lastLogoff()); rb.writeZero(1); rb.writeZero(4); rb.writeZero(4);
            xseq(rb, G, 5, 7); rb.writeBytes(utf8(m.pnote())); xseq(rb, G, 4); rb.writeZero(8); rb.writeZero(4); xseq(rb, G, 6, 1, 2);
        }
        rb.writeZero(4); rb.writeZero(4); rb.writeBytes(utf8(GINFO)); rb.writeZero(4); rb.writeBytes(utf8(MOTD));
    }
}
byte[] rosterBody = get(rb);
Packet rosterPacket = pk(h.SMSG_GUILD_ROSTER(), rosterBody);
scala.collection.immutable.Map<Object, GuildMember> roster = h.parseGuildRoster(rosterPacket);
full(rosterPacket, "guild_roster");
h.guildRoster().$plus$plus$eq(roster);
TreeMap<Long, GuildMember> sortedRoster = new TreeMap<>(Long::compareUnsigned);
for (Map.Entry<Object, GuildMember> e : mapAsJavaMap(roster).entrySet()) sortedRoster.put((Long) e.getKey(), e.getValue());
List<String> memberJson = new ArrayList<>();
for (Map.Entry<Long, GuildMember> e : sortedRoster.entrySet()) {
    GuildMember m = e.getValue();
    memberJson.add(obj("guid", u64(e.getKey()), "name", q(m.name()), "is_online", Boolean.toString(m.isOnline()), "char_class", u8(m.charClass()),
        "level", u8(m.level()), "zone_id", n(m.zoneId()), "last_logoff", Float.toString(m.lastLogoff()),
        "public_note", q(m.publicNote()), "officer_note", q(m.officerNote())));
}
parse("guild_roster", "online_and_offline", h.SMSG_GUILD_ROSTER(), rosterBody, "{}", obj("motd", optS(h.guildMotd()), "members", arr(memberJson)));

// guild events reach handleGuildEvent through channelRead (the handle_* methods are private)
String kind(int ev) {
    if (ev == GE.GE_PROMOTED()) return "promoted";
    if (ev == GE.GE_DEMOTED()) return "demoted";
    if (ev == GE.GE_MOTD()) return "motd";
    if (ev == GE.GE_JOINED()) return "joined";
    if (ev == GE.GE_LEFT()) return "left";
    if (ev == GE.GE_REMOVED()) return "removed";
    if (ev == GE.GE_SIGNED_ON()) return "online";
    if (ev == GE.GE_SIGNED_OFF()) return "offline";
    return null;
}
void event(String name, String label, int opcode, byte[] body, String input) {
    Cap.reset();
    channel.writeInbound(pk(opcode, body));
    String result = Cap.hits == 0 ? "null" : obj("event", u8(Cap.ev), "kind", kind(Cap.ev) == null ? "null" : q(kind(Cap.ev)), "messages", strs(Cap.msgs));
    parse(name, label, opcode, body, input, result);
}
for (Object[] ge : new Object[][]{{"promoted", GE.GE_PROMOTED(), List.of("Officer", "Somebody", "Veteran")},
        {"removed", GE.GE_REMOVED(), List.of("Somebody", "Officer")}, {"online", GE.GE_SIGNED_ON(), List.of("Somebody")},
        {"motd", GE.GE_MOTD(), List.of("New guild motd")}}) {
    @SuppressWarnings("unchecked") List<String> ss = (List<String>) ge[2];
    ByteBuf b = Unpooled.buffer(); b.writeByte((Integer) ge[1]); b.writeByte(ss.size()); for (String s : ss) cstr(b, s);
    event("guild_event", (String) ge[0], h.SMSG_GUILD_EVENT(), get(b), "{}");
}

// server motd (no SMSG_MOTD on Vanilla)
if (!EXP.equals("vanilla")) {
    List<String> lines = List.of("Welcome to KatRealm", "Have fun");
    ByteBuf b = Unpooled.buffer();
    if (EXP.equals("mop")) {
        bits(b, lines.size(), 4); for (String l : lines) bits(b, utf8(l).length, 7); flush(b); for (String l : lines) b.writeBytes(utf8(l));
    } else {
        b.writeIntLE(lines.size()); for (String l : lines) cstr(b, l);
    }
    byte[] body = get(b);
    int op = ((GamePacketHandlerTBC) h).SMSG_MOTD();
    Packet p = pk(op, body);
    List<String> got = new ArrayList<>();
    for (ChatMessage m : seqAsJavaList(((GamePacketHandlerTBC) h).parseServerMotd(p))) got.add(m.message());
    full(p, "motd");
    parse("motd", "two_lines", op, body, "{}", obj("lines", strs(got)));
}

// notification
String NOTE = "Server notification: héllo";
ByteBuf nb = Unpooled.buffer();
switch (EXP) {
    case "cata" -> { bits(nb, utf8(NOTE).length, 13); flush(nb); nb.writeBytes(utf8(NOTE)); }
    case "mop" -> { bits(nb, utf8(NOTE).length, 12); flush(nb); nb.writeBytes(utf8(NOTE)); }
    default -> cstr(nb, NOTE);
}
byte[] noteBody = get(nb);
Packet noteP = pk(h.SMSG_NOTIFICATION(), noteBody);
String note = h.parseNotification(noteP);
full(noteP, "notification");
parse("notification", "text", h.SMSG_NOTIFICATION(), noteBody, "{}", obj("text", q(note)));

// invalidate
ByteBuf ib = Unpooled.buffer();
if (EXP.equals("mop")) { byte[] G = le64(OTHER); bseq(ib, G, 6, 3, 1, 2, 7, 5, 0, 4); xseq(ib, G, 7, 1, 2, 3, 6, 0, 4, 5); } else ib.writeLongLE(OTHER);
byte[] invBody = get(ib);
Packet invP = pk(h.SMSG_INVALIDATE_PLAYER(), invBody);
long inv = h.parseInvalidatePlayer(invP);
full(invP, "invalidate");
parse("invalidate", "guid", h.SMSG_INVALIDATE_PLAYER(), invBody, "{}", obj("guid", u64(inv)));

// MoP guild event packets, against the roster and ranks parsed above
if (EXP.equals("mop")) {
    var M = (GamePacketHandlerMoP18414) h;
    ByteBuf b = Unpooled.buffer(); bits(b, utf8("New guild motd").length, 10); flush(b); b.writeBytes(utf8("New guild motd"));
    event("guild_motd", "motd", M.SMSG_GUILD_MOTD(), get(b), "{}");

    String snapshot = obj("members", arr(List.of(obj("guid", u64(0x8877665544332211L), "name", q("Somebody")),
        obj("guid", u64(0x0000000000002F4AL), "name", q("Altchar")))), "ranks", "{" + String.join(",", rankJson) + "}");
    for (Object[] ru : new Object[][]{{"promoted", 0x8877665544332211L, 0x0000000000002F4AL, 1, 2},
            {"demoted", 0x8877665544332211L, 0x0000000000002F4AL, 0, 3},
            {"guid_not_in_roster", 0x00000000DEAD0001L, 0x0000000000002F4AL, 1, 2},
            {"target_not_in_roster", 0x8877665544332211L, 0x00000000DEAD0001L, 1, 2},
            {"rank_not_found", 0x8877665544332211L, 0x0000000000002F4AL, 1, 9}}) {
        byte[] G = le64((Long) ru[1]), T = le64((Long) ru[2]);
        ByteBuf u = Unpooled.buffer();
        bseq(u, T, 5, 6); bseq(u, G, 0, 1); bseq(u, T, 3); bseq(u, G, 4); bseq(u, T, 2); bseq(u, G, 6, 3, 7); bseq(u, T, 4, 0, 1);
        bseq(u, G, 2); bseq(u, T, 7); bit(u, (Integer) ru[3]); bseq(u, G, 5); flush(u);
        xseq(u, T, 2); xseq(u, G, 1); xseq(u, T, 6, 1, 5); xseq(u, G, 0); u.writeIntLE((Integer) ru[4]); xseq(u, G, 3, 7); xseq(u, T, 7);
        xseq(u, G, 2); xseq(u, T, 3, 4); xseq(u, G, 6, 5); xseq(u, T, 0); xseq(u, G, 4);
        event("guild_ranks_update", (String) ru[0], M.SMSG_GUILD_RANKS_UPDATE(), get(u),
            obj("guid", u64((Long) ru[1]), "target_guid", u64((Long) ru[2]), "rank_order", n((Integer) ru[3]), "rank", n((Integer) ru[4]), "snapshot", snapshot));
    }

    byte[] G = le64(0x0700000000C0FFEEL);
    ByteBuf ia = Unpooled.buffer();
    bseq(ia, G, 6, 1, 3); bits(ia, utf8("Newbie").length, 6); bseq(ia, G, 7, 4, 2, 5, 0); flush(ia);
    xseq(ia, G, 2, 4, 1, 6, 5); ia.writeZero(4); xseq(ia, G, 3, 0); ia.writeBytes(utf8("Newbie")); xseq(ia, G, 7);
    event("guild_invite_accept", "joined", M.SMSG_GUILD_INVITE_ACCEPT(), get(ia), "{}");

    for (boolean online : new boolean[]{true, false}) {
        ByteBuf ml = Unpooled.buffer();
        bseq(ml, G, 0, 6); bit(ml, 0); bseq(ml, G, 2, 5, 3); bits(ml, utf8("Somebody").length, 6); bseq(ml, G, 1, 7, 4); bit(ml, online ? 1 : 0); flush(ml);
        xseq(ml, G, 3, 2, 0); ml.writeZero(4); xseq(ml, G, 6); ml.writeBytes(utf8("Somebody")); xseq(ml, G, 4, 5, 7, 1);
        event("guild_member_logged", online ? "online" : "offline", M.SMSG_GUILD_MEMBER_LOGGED(), get(ml), "{}");
    }

    for (boolean kicked : new boolean[]{true, false}) {
        byte[] K = le64(0x0000000000ABCDEFL);
        ByteBuf lv = Unpooled.buffer();
        bseq(lv, G, 2); bits(lv, utf8("Somebody").length, 6); bseq(lv, G, 6, 5); bit(lv, kicked ? 1 : 0);
        if (kicked) { bits(lv, 0, 2); bits(lv, utf8("Officer").length, 6); bseq(lv, K, 1, 3, 4, 2, 5, 7, 6, 0); bit(lv, 0); }
        bseq(lv, G, 1, 0, 3, 4, 7); flush(lv);
        if (kicked) { xseq(lv, K, 1, 3, 5, 2, 0, 4, 6, 7); lv.writeBytes(utf8("Officer")); lv.writeZero(4); }
        lv.writeBytes(utf8("Somebody")); xseq(lv, G, 1); lv.writeZero(4); xseq(lv, G, 0, 4, 2, 3, 6, 5, 7);
        event("guild_leave", kicked ? "kicked" : "left", M.SMSG_GUILD_LEAVE(), get(lv), "{}");
    }
}

h.executorService().shutdownNow();
write("packets_" + EXP, obj("build", arr(builds), "parse", arr(parses)));
System.out.println("KAT done " + EXP);
/exit
