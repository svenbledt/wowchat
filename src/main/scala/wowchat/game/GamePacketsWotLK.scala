package wowchat.game

trait GamePacketsWotLK extends GamePacketsTBC {

  override val SMSG_GM_MESSAGECHAT = 0x03B3
  override val CMSG_KEEP_ALIVE = 0x0407

  // Conquest of Azeroth client attestation
  val SMSG_CLIENT_ATTESTATION = 0x06E6
  val CMSG_CLIENT_ATTESTATION = 0x06E7
}
