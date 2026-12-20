package wowchat.discord

import java.awt.Color
import java.util.concurrent.{Executors, ScheduledFuture, ThreadFactory, TimeUnit}

import com.typesafe.scalalogging.StrictLogging
import net.dv8tion.jda.api.components.container.{Container, ContainerChildComponent}
import net.dv8tion.jda.api.components.separator.Separator
import net.dv8tion.jda.api.components.textdisplay.TextDisplay

import scala.collection.JavaConverters._
import scala.collection.mutable

// A Details! (damage meter addon) report pasted into chat: one header line followed by one line per player
case class DetailsReport(sender: String, header: String, rows: Seq[String])

// Where a report was said: chat type, channel name (lowercase) and sender
case class DetailsReportKey(wowType: Byte, wowChannel: Option[String], sender: String)

// Collects the lines of a Details! report as they arrive (the addon sends one chat message per line)
// and hands the whole report over once its sender stops sending lines.
class DetailsReportCollector(onReport: (DetailsReportKey, DetailsReport) => Unit) extends StrictLogging {

  // The report is posted once its sender has sent no new line for this long. The lines are not sent
  // all at once (chat throttling), so every new line restarts the wait.
  private val IDLE_FLUSH_MS = 5000L
  // Details! reports at most a few dozen lines; stop collecting if someone keeps going
  private val MAX_ROWS = 40

  private class Pending(val header: String) {
    val rows = mutable.ArrayBuffer.empty[String]
    var flushTask: Option[ScheduledFuture[_]] = None
  }

  private val pending = mutable.Map.empty[DetailsReportKey, Pending]

  private val scheduler = Executors.newSingleThreadScheduledExecutor(new ThreadFactory {
    override def newThread(r: Runnable): Thread = {
      val thread = new Thread(r, "details-reports")
      thread.setDaemon(true)
      thread
    }
  })

  // Returns true if the line belongs to a Details! report and must not be relayed on its own
  def offer(key: DetailsReportKey, message: String): Boolean = synchronized {
    if (DetailsReports.isHeader(message)) {
      flush(key)
      val report = new Pending(message.trim)
      pending += key -> report
      scheduleFlush(key, report)
      true
    } else {
      pending.get(key) match {
        case Some(report) if DetailsReports.isRow(message) && report.rows.size < MAX_ROWS =>
          report.rows += message.trim
          scheduleFlush(key, report)
          true
        case Some(_) =>
          // The sender said something else: the report is over
          flush(key)
          false
        case None =>
          false
      }
    }
  }

  private def scheduleFlush(key: DetailsReportKey, report: Pending): Unit = {
    report.flushTask.foreach(_.cancel(false))
    report.flushTask = Some(scheduler.schedule(new Runnable {
      override def run(): Unit = DetailsReportCollector.this.synchronized {
        // Only flush if this report is still the one pending for the key
        if (pending.get(key).exists(_ eq report)) {
          flush(key)
        }
      }
    }, IDLE_FLUSH_MS, TimeUnit.MILLISECONDS))
  }

  private def flush(key: DetailsReportKey): Unit = {
    pending.remove(key).foreach(report => {
      report.flushTask.foreach(_.cancel(false))
      try {
        onReport(key, DetailsReport(key.sender, report.header, report.rows.toList))
      } catch {
        case e: Exception => logger.error("Failed to send Details! report to Discord", e)
      }
    })
  }
}

// Parses and renders Details! reports as Discord Components V2 cards
object DetailsReports {

  // "Details!: Damage Done for The Abominable Greench [19:44 EF]"
  private val HEADER = """(?i)^\s*Details!\s*:?\s+(.+?)\s*$""".r
  private val HEADER_PARTS = """^(.+?)(?:\s+for\s+(.+?))?(?:\s*\[([^\]]+)\])?$""".r
  // "1. Necro Rexxan .... 3.87M (3.3k, 16.1%)"
  private val ROW_START = """^\s*\d+\.\s+\S.*$""".r
  private val ROW = """^\s*(\d+)\.\s+(.+?)(?:\s+\.+)?\s+(\d[\d.,]*\s*[KkMmBbGg]?)(?:\s*\((.*)\))?\s*$""".r

  private val DAMAGE_COLOR = new Color(0xC0392B)
  private val HEALING_COLOR = new Color(0x2ECC71)
  private val TAKEN_COLOR = new Color(0xE67E22)
  private val DEATHS_COLOR = new Color(0x7F8C8D)
  private val DEFAULT_COLOR = new Color(0xF1C40F)

  // Components V2 messages allow 4000 characters of text in total; leave headroom for header/footer
  private val MAX_LIST_TEXT = 3500

  def isHeader(message: String): Boolean = HEADER.findFirstIn(message).isDefined

  def isRow(message: String): Boolean = ROW_START.findFirstIn(message).isDefined

  // Text used for logging and the channel's filters
  def toPlainText(report: DetailsReport): String = (report.header +: report.rows).mkString("\n")

  // One container per message; split into several when the report is too long for one message
  def render(report: DetailsReport): Seq[Container] = {
    val headerText = report.header match {
      case HEADER(rest) => rest
      case other => other
    }
    val (title, target, time) = headerText match {
      case HEADER_PARTS(t, tg, tm) => (t, Option(tg), Option(tm))
      case other => (other, None, None)
    }
    val lowerTitle = title.toLowerCase
    val (emoji, color) =
      if (lowerTitle.contains("heal")) ("💚", HEALING_COLOR)
      else if (lowerTitle.contains("taken")) ("🛡️", TAKEN_COLOR)
      else if (lowerTitle.contains("death")) ("💀", DEATHS_COLOR)
      else if (lowerTitle.contains("damage") || lowerTitle.contains("dps")) ("⚔️", DAMAGE_COLOR)
      else ("📊", DEFAULT_COLOR)

    val subtitle = Seq(target.map(t => s"**${escape(t)}**"), time.map(escape)).flatten.mkString("  ·  ")
    val titleBlock = s"## $emoji ${escape(title)}" + (if (subtitle.nonEmpty) s"\n$subtitle" else "")

    val lines = if (report.rows.isEmpty) Seq("No entries.") else report.rows.map(formatRow)
    val footer = s"Details! report by ${escape(report.sender)}" +
      (if (report.rows.nonEmpty) s"  ·  ${report.rows.size} entr${if (report.rows.size != 1) "ies" else "y"}" else "")

    val chunks = mutable.ArrayBuffer(new StringBuilder)
    lines.foreach(line => {
      if (chunks.last.nonEmpty && chunks.last.length + line.length + 1 > MAX_LIST_TEXT) {
        chunks += new StringBuilder
      }
      if (chunks.last.nonEmpty) {
        chunks.last.append('\n')
      }
      chunks.last.append(line)
    })

    chunks.zipWithIndex.map {
      case (chunk, index) =>
        val children = mutable.ArrayBuffer.empty[ContainerChildComponent]
        if (index == 0) {
          children += TextDisplay.of(titleBlock)
          children += Separator.createDivider(Separator.Spacing.SMALL)
        }
        children += TextDisplay.of(chunk.toString)
        if (index == chunks.size - 1) {
          children += Separator.createDivider(Separator.Spacing.SMALL)
          children += TextDisplay.of(s"-# $footer")
        }
        Container.of(children.asJava).withAccentColor(color)
    }
  }

  private def formatRow(row: String): String = {
    row match {
      case ROW(rank, name, amount, extra) =>
        val details = Option(extra).toSeq
          .flatMap(_.split(",").map(_.trim).filter(_.nonEmpty))
          .map(escape)
        (Seq(s"${rankLabel(rank.toInt)} **${escape(name.trim)}**", s"**${escape(amount)}**") ++ details)
          .mkString("  ·  ")
      case other =>
        escape(other)
    }
  }

  private def rankLabel(rank: Int): String = rank match {
    case 1 => "🥇"
    case 2 => "🥈"
    case 3 => "🥉"
    case n => s"`${n}.`"
  }

  // Escape Discord markdown in text from the game
  private def escape(text: String): String = {
    text.replace("\\", "\\\\").replace("*", "\\*").replace("_", "\\_").replace("~", "\\~")
      .replace("`", "\\`").replace("|", "\\|").replace("#", "\\#")
  }
}
