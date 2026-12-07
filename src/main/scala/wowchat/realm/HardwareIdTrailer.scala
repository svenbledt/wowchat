package wowchat.realm

import java.nio.charset.StandardCharsets
import java.security.MessageDigest

import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import wowchat.common.{Global, WowChatConfig}

/**
  * The hardware ID trailer Conquest of Azeroth logon servers expect after the account name
  * of the logon challenge. A challenge without it is refused as "version invalid".
  *
  * Layout: version (1), platform, component count, then per component a kind byte and a
  * 32 byte hash, then the payload length (u16 LE) and the magic "CHW1".
  *
  * The bridge runs in a container with no hardware of its own to report, so it sends one
  * stable identity instead: a system UUID component derived from the configured
  * hardware_id, or from the account name when none is set. It stays the same across
  * restarts and redeploys, so the server sees one machine for this bot.
  */
object HardwareIdTrailer {

  val Version: Byte = 1
  val PlatformWindows: Byte = 0
  val KindSystemUuid: Byte = 1
  val HashSize = 32
  val MaxComponents = 8

  private val Magic = Array[Byte]('C', 'H', 'W', '1')

  private val Key = Array(
    0x27, 0x90, 0x39, 0x05, 0xd8, 0x5a, 0x4d, 0x78, 0xf5, 0x0c, 0x76, 0x13, 0x6f, 0x6f, 0x05, 0x3b,
    0x4d, 0xf0, 0x6f, 0x9a, 0xaf, 0xbf, 0x5f, 0xbc, 0xb1, 0xb5, 0x65, 0x32, 0x16, 0x88, 0xc5, 0xd7
  ).map(_.toByte)

  case class Component(kind: Byte, hash: Array[Byte])

  /** Trims white space from the ends, drops every space and '-', upper-cases ASCII letters. */
  def normalise(raw: String): String = {
    raw
      .dropWhile(isTrimmed).reverse.dropWhile(isTrimmed).reverse
      .filterNot(c => c == ' ' || c == '-')
      .map(c => if (c >= 'a' && c <= 'z') (c - 32).toChar else c)
  }

  private def isTrimmed(c: Char): Boolean = {
    c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\u000b' || c == '\f'
  }

  /** HMAC-SHA256 of the kind byte followed by the normalised value. */
  def hash(kind: Byte, normalised: String): Array[Byte] = {
    val mac = Mac.getInstance("HmacSHA256")
    mac.init(new SecretKeySpec(Key, "HmacSHA256"))
    mac.update(kind)
    mac.doFinal(normalised.getBytes(StandardCharsets.UTF_8))
  }

  /** Components sorted by kind, the first of each kind kept, at most 8. */
  def encode(platform: Byte, components: Seq[Component]): Array[Byte] = {
    val kept = components
      .filter(c => c.hash.length == HashSize && c.hash.exists(_ != 0))
      .groupBy(_.kind).values.map(_.head).toSeq
      .sortBy(_.kind)
      .take(MaxComponents)

    val payload = Array(Version, platform, kept.length.toByte) ++
      kept.flatMap(c => c.kind +: c.hash)

    payload ++ Array((payload.length & 0xFF).toByte, (payload.length >> 8).toByte) ++ Magic
  }

  /** The 32 hex digit system UUID this bridge reports for an identity text. */
  def uuidOf(identity: String): String = {
    MessageDigest.getInstance("SHA-256")
      .digest(("wowchat:" + identity).getBytes(StandardCharsets.UTF_8))
      .take(16)
      .map(b => f"${b & 0xFF}%02X")
      .mkString
  }

  /** The trailer this bridge sends with its configuration; empty when it sends none. */
  def configured: Array[Byte] = {
    if (!WowChatConfig.isCoa) {
      Array.empty[Byte]
    } else {
      Global.config.wow.hardwareId match {
        case Some(id) if id.equalsIgnoreCase("off") => Array.empty[Byte]
        case Some(id) => forIdentity(id)
        case None => forIdentity(new String(Global.config.wow.account, StandardCharsets.UTF_8))
      }
    }
  }

  /** The kind and hash of each component of a trailer made by encode. */
  def components(trailer: Array[Byte]): Seq[(Byte, Array[Byte])] = {
    if (trailer.length < 9) {
      Seq.empty
    } else {
      (0 until trailer(2)).map(i => {
        val at = 3 + i * (1 + HashSize)
        (trailer(at), trailer.slice(at + 1, at + 1 + HashSize))
      })
    }
  }

  /** The trailer for this bridge: one system UUID component for the given identity. */
  def forIdentity(identity: String): Array[Byte] = {
    encode(PlatformWindows, Seq(Component(KindSystemUuid, hash(KindSystemUuid, normalise(uuidOf(identity))))))
  }
}
