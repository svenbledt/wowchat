package wowchat.game

import java.io.File
import java.nio.charset.StandardCharsets
import java.nio.file.{Files, Paths}
import java.security.MessageDigest

import com.typesafe.scalalogging.StrictLogging
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import wowchat.common.Global

import scala.collection.mutable.ArrayBuffer

/**
  * Client attestation of Conquest of Azeroth servers: the world server asks (SMSG 0x6E6) for proof
  * that the program is an approved client build, at login and again at random times, and holds or
  * drops the connection without a valid answer (CMSG 0x6E7).
  *
  * A proof is an HMAC, keyed from the session key, over a digest of the build's executable sections
  * and the bytes of 8 ranges inside them that follow from the challenge's nonce. The bridge has no
  * client code of its own, so it measures a copy of an approved client program instead, the file
  * named by attestation_build, the same way the server measures its copy.
  */
object ClientAttestation extends StrictLogging {

  val ProtocolVersion = 1
  val NonceSize = 32
  val ChallengeSize = 1 + 1 + 4 + NonceSize
  val BuildTagSize = 16

  private val PurposeLogin = 1
  private val PurposeHeartbeat = 2
  private val RangeCount = 8
  private val MinRangeSize = 256L
  private val MaxRangeSize = 2048L
  private val MaxHwidComponents = 8

  private val MaxImageSize = 1L << 30
  private val MaxSections = 96
  private val MaxFixups = 8 << 20
  private val SectionExecute = 0x20000000L
  private val SectionWrite = 0x80000000L
  private val DirectoryBaseReloc = 5
  private val DirectoryIat = 12
  private val RelocAbsolute = 0
  private val RelocHighLow = 3
  private val RelocDir64 = 10

  case class Region(rva: Long, size: Long)

  /** What an answer needs of an approved build: its tag, its digest and its measured sections. */
  class Build(val tag: Array[Byte], val digest: Array[Byte], val regions: Vector[Region], val regionBytes: Vector[Array[Byte]]) {
    def tagHex: String = tag.map(b => f"${b & 0xFF}%02x").mkString
  }

  private case class Fixup(rva: Long, width: Int)
  private case class Section(virtualSize: Long, virtualAddress: Long, rawSize: Long, rawPointer: Long, characteristics: Long)
  private case class Headers(is64: Boolean, machine: Int, sectionCount: Int, timeDateStamp: Long, sizeOfImage: Long,
                             sizeOfHeaders: Long, imageBase: Long, sectionTable: Long, relocDirectory: Region, iatDirectory: Region)

  private class Refused(reason: String) extends Exception(reason)

  /** The build named by attestation_build, measured once; None when unset or not measurable. */
  lazy val configured: Option[Build] = {
    Global.config.wow.attestationBuild.flatMap(buildFile).flatMap(path => {
      try {
        load(Files.readAllBytes(Paths.get(path))) match {
          case Right(build) =>
            logger.info(s"Client attestation ready: $path, build tag ${build.tagHex}")
            Some(build)
          case Left(reason) =>
            logger.error(s"Client attestation is off: $path cannot be measured ($reason)")
            None
        }
      } catch {
        case e: Exception =>
          logger.error(s"Client attestation is off: $path cannot be read (${e.getMessage})")
          None
      }
    })
  }

  /** The configured file, or the newest file of the configured folder. */
  private def buildFile(configured: String): Option[String] = {
    val file = new File(configured)
    if (!file.isDirectory) {
      if (!file.exists) {
        logger.error(s"Client attestation is off: $configured does not exist")
      }
      Some(configured).filter(_ => file.exists)
    } else {
      val files = Option(file.listFiles).map(_.toSeq).getOrElse(Seq.empty).filter(_.isFile)
      if (files.isEmpty) {
        logger.warn(s"Client attestation is off: no client program in $configured. " +
          "The server will disconnect the bot once it enforces the check.")
        None
      } else {
        if (files.length > 1) {
          logger.warn(s"$configured holds ${files.length} files; using the newest")
        }
        Some(files.maxBy(_.lastModified).getPath)
      }
    }
  }

  /** Measures a client program file the way the server measures its approved copy. */
  def load(file: Array[Byte]): Either[String, Build] = {
    try {
      val headers = readHeaders(file)
      val image = mapFile(file, headers)
      val sections = (0 until headers.sectionCount).map(readSection(image, headers, _))

      val regions = ArrayBuffer.empty[Region]
      sections.foreach(section => {
        if (!inside(section.virtualAddress, section.virtualSize, headers.sizeOfImage)) refuse("section outside the image")
        if ((section.characteristics & SectionExecute) != 0) {
          if ((section.characteristics & SectionWrite) != 0) refuse("writable executable section")
          if (section.virtualSize == 0) refuse("empty executable section")
          regions += Region(section.virtualAddress, section.virtualSize)
        }
      })
      if (regions.isEmpty) refuse("no executable section")
      val sorted = regions.sortBy(_.rva).toVector
      sorted.zip(sorted.drop(1)).foreach { case (a, b) =>
        if (b.rva < a.rva + a.size) refuse("overlapping executable sections")
      }

      val masks = ArrayBuffer.empty[Region]
      val iat = headers.iatDirectory
      if (iat.size != 0) {
        if (!inside(iat.rva, iat.size, headers.sizeOfImage)) refuse("import address table outside the image")
        sorted.foreach(region => {
          val start = math.max(iat.rva, region.rva)
          val end = math.min(iat.rva + iat.size, region.rva + region.size)
          if (start < end) masks += Region(start, end - start)
        })
      }

      val fixups = readFixups(image, headers, sorted)

      val regionBytes = sorted.map(region => {
        val bytes = java.util.Arrays.copyOfRange(image, region.rva.toInt, (region.rva + region.size).toInt)
        val from = lowerBound(fixups, region.rva)
        var i = from
        while (i < fixups.length && fixups(i).rva < region.rva + region.size) {
          val fixup = fixups(i)
          val at = (fixup.rva - region.rva).toInt
          if (fixup.width == 8) {
            storeU64(bytes, at, u64(image, fixup.rva) - headers.imageBase)
          } else {
            storeU32(bytes, at, u32(image, fixup.rva) - (headers.imageBase & 0xFFFFFFFFL))
          }
          i += 1
        }
        masks.foreach(mask => {
          val start = math.max(mask.rva, region.rva)
          val end = math.min(mask.rva + mask.size, region.rva + region.size)
          if (start < end) java.util.Arrays.fill(bytes, (start - region.rva).toInt, (end - region.rva).toInt, 0.toByte)
        })
        bytes
      })

      val digest = sha256()
      digest.update(label("coa-warden image v1"))
      digest.update(le32(sorted.length))
      sorted.zip(regionBytes).foreach { case (region, bytes) =>
        digest.update(le32(region.rva))
        digest.update(le32(region.size))
        digest.update(bytes)
      }

      val tag = sha256()
      tag.update(label("coa-warden build v1"))
      tag.update(le32(if (headers.is64) 1 else 0))
      tag.update(le32(headers.machine))
      tag.update(le32(headers.timeDateStamp))
      tag.update(le32(headers.sizeOfImage))
      tag.update(le32(sorted.length))
      sorted.foreach(region => {
        tag.update(le32(region.rva))
        tag.update(le32(region.size))
      })
      tag.update(le32(masks.length))
      tag.update(le32(fixups.length))

      Right(new Build(tag.digest.take(BuildTagSize), digest.digest, sorted, regionBytes))
    } catch {
      case e: Refused => Left(e.getMessage)
      case _: IndexOutOfBoundsException => Left("truncated file")
    }
  }

  /**
    * The answer to a challenge, or None when the challenge is malformed.
    * hwid holds the kind and hash of each hardware ID component sent at login.
    */
  def respond(build: Build, challenge: Array[Byte], sessionKey: Array[Byte], hwid: Seq[(Byte, Array[Byte])]): Option[Array[Byte]] = {
    if (challenge.length != ChallengeSize || sessionKey.isEmpty || hwid.length > MaxHwidComponents) {
      return None
    }
    val version = challenge(0) & 0xFF
    val purpose = challenge(1) & 0xFF
    if (version != ProtocolVersion || (purpose != PurposeLogin && purpose != PurposeHeartbeat)) {
      return None
    }
    val sequence = u32(challenge, 2)
    val nonce = challenge.slice(6, 6 + NonceSize)

    val keyMac = hmac(sessionKey)
    keyMac.update(label("coa-warden attestation key v1"))
    val key = keyMac.doFinal

    val ranges = deriveRanges(nonce, build.regions)

    val mac = hmac(key)
    mac.update(label("coa-warden response v1"))
    mac.update(le32(version))
    mac.update(le32(purpose))
    mac.update(le32(sequence))
    mac.update(nonce)
    mac.update(build.tag)
    mac.update(build.digest)
    mac.update(le32(hwid.length))
    hwid.foreach { case (kind, hash) =>
      mac.update(le32(kind & 0xFF))
      mac.update(hash)
    }
    mac.update(le32(ranges.length))
    ranges.foreach(range => {
      mac.update(le32(range.rva))
      mac.update(le32(range.size))
      mac.update(readRange(build, range))
    })

    Some(
      Array(ProtocolVersion.toByte) ++ le32(sequence) ++ build.tag ++ Array(hwid.length.toByte) ++
        hwid.flatMap { case (kind, hash) => kind +: hash } ++ mac.doFinal
    )
  }

  private def deriveRanges(nonce: Array[Byte], regions: Vector[Region]): Vector[Region] = {
    val total = regions.map(_.size).sum
    if (total == 0) {
      return Vector.empty
    }
    (0 until RangeCount).flatMap(index => {
      val hash = sha256()
      hash.update(label("coa-warden range v1"))
      hash.update(nonce)
      hash.update(le32(index))
      val digest = hash.digest
      var position = java.lang.Long.remainderUnsigned(u64(digest, 0), total)
      val wanted = MinRangeSize + u32(digest, 8) % (MaxRangeSize - MinRangeSize + 1)
      var found: Option[Region] = None
      val it = regions.iterator
      while (found.isEmpty && it.hasNext) {
        val region = it.next
        if (position >= region.size) {
          position -= region.size
        } else {
          found = Some(Region(region.rva + position, math.min(wanted, region.size - position)))
        }
      }
      found
    }).toVector
  }

  private def readRange(build: Build, range: Region): Array[Byte] = {
    build.regions.indices
      .find(i => range.rva >= build.regions(i).rva && range.rva - build.regions(i).rva < build.regions(i).size)
      .map(i => {
        val from = (range.rva - build.regions(i).rva).toInt
        java.util.Arrays.copyOfRange(build.regionBytes(i), from, from + range.size.toInt)
      })
      .getOrElse(new Array[Byte](range.size.toInt))
  }

  private def readHeaders(data: Array[Byte]): Headers = {
    val size = data.length.toLong
    if (size < 0x40 || data(0) != 'M' || data(1) != 'Z') refuse("not a PE image")
    val pe = u32(data, 0x3C)
    if (pe + 24 > size || u32(data, pe) != 0x00004550L) refuse("missing PE signature")
    val coff = pe + 4
    val machine = u16(data, coff)
    val sectionCount = u16(data, coff + 2)
    val timeDateStamp = u32(data, coff + 4)
    val optionalSize = u16(data, coff + 16).toLong
    val opt = pe + 24
    if (opt + optionalSize > size || optionalSize < 96) refuse("truncated optional header")
    val (is64, imageBase, directoryCountOffset, directoryOffset) = u16(data, opt) match {
      case 0x10b => (false, u32(data, opt + 28), 92L, 96L)
      case 0x20b => (true, u64(data, opt + 24), 108L, 112L)
      case _ => refuse("unknown optional header")
    }
    if (optionalSize < directoryOffset) refuse("truncated optional header")
    val sizeOfImage = u32(data, opt + 56)
    val sizeOfHeaders = u32(data, opt + 60)
    val directoryCount = u32(data, opt + directoryCountOffset)

    def directory(index: Int): Region = {
      if (index >= directoryCount || directoryOffset + (index + 1) * 8 > optionalSize) {
        Region(0, 0)
      } else {
        Region(u32(data, opt + directoryOffset + index * 8), u32(data, opt + directoryOffset + index * 8 + 4))
      }
    }

    val sectionTable = opt + optionalSize
    if (sectionCount == 0 || sectionCount > MaxSections) refuse("unreasonable section count")
    if (sectionTable + sectionCount.toLong * 40 > size) refuse("truncated section table")
    if (sizeOfImage == 0 || sizeOfImage > MaxImageSize) refuse("unreasonable image size")

    Headers(is64, machine, sectionCount, timeDateStamp, sizeOfImage, sizeOfHeaders, imageBase, sectionTable,
      directory(DirectoryBaseReloc), directory(DirectoryIat))
  }

  private def readSection(data: Array[Byte], headers: Headers, index: Int): Section = {
    val s = headers.sectionTable + index.toLong * 40
    Section(u32(data, s + 8), u32(data, s + 12), u32(data, s + 16), u32(data, s + 20), u32(data, s + 36))
  }

  /** Lays the file out by RVA the way the loader does, without relocating it. */
  private def mapFile(file: Array[Byte], headers: Headers): Array[Byte] = {
    val fileSize = file.length.toLong
    if (headers.sizeOfHeaders > fileSize || headers.sizeOfHeaders > headers.sizeOfImage ||
      headers.sectionTable + headers.sectionCount.toLong * 40 > headers.sizeOfHeaders) {
      refuse("headers do not fit the file")
    }
    val mapped = new Array[Byte](headers.sizeOfImage.toInt)
    System.arraycopy(file, 0, mapped, 0, headers.sizeOfHeaders.toInt)
    (0 until headers.sectionCount).foreach(index => {
      val section = readSection(file, headers, index)
      if (!inside(section.virtualAddress, section.virtualSize, headers.sizeOfImage)) refuse("section outside the image")
      if (section.virtualAddress < headers.sizeOfHeaders && section.virtualSize != 0) refuse("section overlaps the headers")
      val stored = math.min(section.rawSize, section.virtualSize)
      if (stored != 0) {
        if (!inside(section.rawPointer, stored, fileSize)) refuse("section data outside the file")
        System.arraycopy(file, section.rawPointer.toInt, mapped, section.virtualAddress.toInt, stored.toInt)
      }
    })
    mapped
  }

  /** The relocated addresses inside the measured regions, sorted by RVA. */
  private def readFixups(image: Array[Byte], headers: Headers, regions: Vector[Region]): Array[Fixup] = {
    val directory = headers.relocDirectory
    val fixups = ArrayBuffer.empty[Fixup]
    if (directory.size == 0) {
      return fixups.toArray
    }
    if (!inside(directory.rva, directory.size, headers.sizeOfImage)) refuse("relocation directory outside the image")

    def regionOf(rva: Long): Option[Region] = regions.find(region => rva >= region.rva && rva - region.rva < region.size)

    var offset = 0L
    var finished = false
    while (!finished && directory.size - offset >= 8) {
      val pageRva = u32(image, directory.rva + offset)
      val blockSize = u32(image, directory.rva + offset + 4)
      if (pageRva == 0 && blockSize == 0) {
        finished = true
      } else {
        if (blockSize < 8 || (blockSize & 1) != 0 || blockSize > directory.size - offset) refuse("malformed relocation block")
        var entry = 8L
        while (entry < blockSize) {
          val raw = u16(image, directory.rva + offset + entry)
          val relocType = raw >> 12
          if (relocType != RelocAbsolute) {
            val rva = pageRva + (raw & 0xFFF)
            if (rva >= headers.sizeOfImage) refuse("relocation outside the image")
            val region = regionOf(rva)
            val width = if (relocType == RelocHighLow) 4 else if (relocType == RelocDir64) 8 else 0
            if (width == 0) {
              if (region.isDefined) refuse("unsupported relocation type in measured code")
            } else {
              val end = rva + width
              region match {
                case None =>
                  if (regions.exists(other => rva < other.rva && end > other.rva)) refuse("relocation straddles measured code")
                case Some(found) =>
                  if (end > found.rva + found.size) refuse("relocation straddles measured code")
                  if (fixups.length >= MaxFixups) refuse("too many relocations")
                  fixups += Fixup(rva, width)
              }
            }
          }
          entry += 2
        }
        offset += blockSize
      }
    }

    val sorted = fixups.sortBy(_.rva).toArray
    var i = 1
    while (i < sorted.length) {
      if (sorted(i).rva < sorted(i - 1).rva + sorted(i - 1).width) refuse("overlapping relocations")
      i += 1
    }
    sorted
  }

  private def lowerBound(fixups: Array[Fixup], rva: Long): Int = {
    var low = 0
    var high = fixups.length
    while (low < high) {
      val mid = (low + high) >>> 1
      if (fixups(mid).rva < rva) low = mid + 1 else high = mid
    }
    low
  }

  private def refuse(reason: String): Nothing = throw new Refused(reason)

  private def inside(rva: Long, size: Long, limit: Long): Boolean = rva <= limit && size <= limit - rva

  private def u16(data: Array[Byte], at: Long): Int = (data(at.toInt) & 0xFF) | ((data(at.toInt + 1) & 0xFF) << 8)

  private def u32(data: Array[Byte], at: Long): Long = u16(data, at).toLong | (u16(data, at + 2).toLong << 16)

  private def u64(data: Array[Byte], at: Long): Long = u32(data, at) | (u32(data, at + 4) << 32)

  private def storeU32(data: Array[Byte], at: Int, value: Long): Unit = {
    (0 until 4).foreach(i => data(at + i) = (value >>> (8 * i)).toByte)
  }

  private def storeU64(data: Array[Byte], at: Int, value: Long): Unit = {
    (0 until 8).foreach(i => data(at + i) = (value >>> (8 * i)).toByte)
  }

  private def le32(value: Long): Array[Byte] = Array(value.toByte, (value >>> 8).toByte, (value >>> 16).toByte, (value >>> 24).toByte)

  private def label(text: String): Array[Byte] = text.getBytes(StandardCharsets.US_ASCII)

  private def sha256(): MessageDigest = MessageDigest.getInstance("SHA-256")

  private def hmac(key: Array[Byte]): Mac = {
    val mac = Mac.getInstance("HmacSHA256")
    mac.init(new SecretKeySpec(key, "HmacSHA256"))
    mac
  }
}
