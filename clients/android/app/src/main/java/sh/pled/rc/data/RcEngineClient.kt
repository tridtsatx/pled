package sh.pled.rc.data

import uniffi.pled_harness_remote_ffi.KeyVault
import uniffi.pled_harness_remote_ffi.RcAttachment
import uniffi.pled_harness_remote_ffi.RcAuthInfo
import uniffi.pled_harness_remote_ffi.RcEngine
import uniffi.pled_harness_remote_ffi.RcEventListener
import uniffi.pled_harness_remote_ffi.RcHistoryPage
import uniffi.pled_harness_remote_ffi.RcHostInfo
import uniffi.pled_harness_remote_ffi.RcModelInfo
import uniffi.pled_harness_remote_ffi.RcPermissionDecision
import uniffi.pled_harness_remote_ffi.RcQuestionAnswer
import uniffi.pled_harness_remote_ffi.RcSessionMeta
import uniffi.pled_harness_remote_ffi.RcSnapshot
import uniffi.pled_harness_remote_ffi.RcTaskInfo
import uniffi.pled_harness_remote_ffi.RcTranscriptItem
import uniffi.pled_harness_remote_ffi.RcUploadedFile

/**
 * Thin Kotlin seam over the generated UniFFI [RcEngine] so unit tests and fallback
 * environments without `libpled_harness_remote_ffi.so` stay cleanly decoupled from JNA.
 */
interface RcEngineClient : AutoCloseable {
    fun protocolVersion(): UInt
    fun listHosts(): List<RcHostInfo>
    fun pairHost(code: String, deviceName: String, label: String?): RcHostInfo
    fun connectHost(hostName: String): RcHostInfo
    fun disconnect()
    fun removeHost(hostName: String)
    fun checkConnection(): Boolean
    fun listSessions(limit: UInt, cwd: String?): List<RcSessionMeta>
    fun searchSessions(query: String): List<RcSessionMeta>
    fun createSession(cwd: String): RcSnapshot
    fun attachSession(id: String): RcSnapshot
    fun attachSessionWindow(id: String, historyLimit: UInt?, afterItemSeq: ULong?): RcSnapshot
    fun cloneSession(id: String, uptoItemSeq: ULong?, exclusive: Boolean, name: String?): RcSessionMeta
    fun renameSession(id: String, name: String?): RcSessionMeta
    fun archiveSession(id: String, archived: Boolean): RcSessionMeta
    fun deleteSession(id: String)
    fun loadOlderHistory(beforeSeq: ULong?, limit: UInt): List<RcTranscriptItem>
    fun loadOlderHistoryPage(beforeSeq: ULong?, limit: UInt): RcHistoryPage
    fun sendMessage(text: String, attachments: List<RcAttachment>, messageId: String?)
    fun uploadFile(name: String, mime: String, bytes: ByteArray): RcUploadedFile
    fun interrupt()
    fun replyPermission(requestId: String, decision: RcPermissionDecision, reason: String?)
    fun replyQuestion(requestId: String, answers: RcQuestionAnswer)
    fun listModels(): List<RcModelInfo>
    fun refreshModels(): List<RcModelInfo>
    fun setModel(provider: String, model: String)
    fun setEffort(effort: String)
    fun setMode(mode: String)
    fun listAuth(): List<RcAuthInfo>
    fun setApiKey(provider: String, key: String, newAccount: Boolean): List<RcAuthInfo>
    fun listTasks(): List<RcTaskInfo>
    fun getSnapshot(): RcSnapshot
}

class UniFFiRcEngineClient(
    stateDir: String,
    vault: KeyVault,
    listener: RcEventListener,
) : RcEngineClient {
    private val engine = RcEngine(stateDir, vault, listener)

    override fun protocolVersion(): UInt = engine.protocolVersion()
    override fun listHosts(): List<RcHostInfo> = engine.listHosts()
    override fun pairHost(code: String, deviceName: String, label: String?): RcHostInfo =
        engine.pairHost(code, deviceName, label)

    override fun connectHost(hostName: String): RcHostInfo = engine.connectHost(hostName)
    override fun disconnect() = engine.disconnect()
    override fun removeHost(hostName: String) = engine.removeHost(hostName)
    override fun checkConnection(): Boolean = engine.checkConnection()
    override fun listSessions(limit: UInt, cwd: String?): List<RcSessionMeta> =
        engine.listSessions(limit, cwd)

    override fun searchSessions(query: String): List<RcSessionMeta> = engine.searchSessions(query)
    override fun createSession(cwd: String): RcSnapshot = engine.createSession(cwd)
    override fun attachSession(id: String): RcSnapshot = engine.attachSession(id)
    override fun attachSessionWindow(id: String, historyLimit: UInt?, afterItemSeq: ULong?): RcSnapshot =
        engine.attachSessionWindow(id, historyLimit, afterItemSeq)
    override fun cloneSession(
        id: String,
        uptoItemSeq: ULong?,
        exclusive: Boolean,
        name: String?,
    ): RcSessionMeta = engine.cloneSession(id, uptoItemSeq, exclusive, name)

    override fun renameSession(id: String, name: String?): RcSessionMeta =
        engine.renameSession(id, name)

    override fun archiveSession(id: String, archived: Boolean): RcSessionMeta =
        engine.archiveSession(id, archived)

    override fun deleteSession(id: String) = engine.deleteSession(id)
    override fun loadOlderHistory(beforeSeq: ULong?, limit: UInt): List<RcTranscriptItem> =
        engine.loadOlderHistory(beforeSeq, limit)

    override fun loadOlderHistoryPage(beforeSeq: ULong?, limit: UInt): RcHistoryPage =
        engine.loadOlderHistoryPage(beforeSeq, limit)

    override fun sendMessage(text: String, attachments: List<RcAttachment>, messageId: String?) =
        engine.sendMessage(text, attachments, messageId)

    override fun uploadFile(name: String, mime: String, bytes: ByteArray): RcUploadedFile =
        engine.uploadFile(name, mime, bytes)

    override fun interrupt() = engine.interrupt()
    override fun replyPermission(requestId: String, decision: RcPermissionDecision, reason: String?) =
        engine.replyPermission(requestId, decision, reason)

    override fun replyQuestion(requestId: String, answers: RcQuestionAnswer) =
        engine.replyQuestion(requestId, answers)

    override fun listModels(): List<RcModelInfo> = engine.listModels()
    override fun refreshModels(): List<RcModelInfo> = engine.refreshModels()
    override fun setModel(provider: String, model: String) = engine.setModel(provider, model)
    override fun setEffort(effort: String) = engine.setEffort(effort)
    override fun setMode(mode: String) = engine.setMode(mode)
    override fun listAuth(): List<RcAuthInfo> = engine.listAuth()
    override fun setApiKey(provider: String, key: String, newAccount: Boolean): List<RcAuthInfo> =
        engine.setApiKey(provider, key, newAccount)

    override fun listTasks(): List<RcTaskInfo> = engine.listTasks()
    override fun getSnapshot(): RcSnapshot = engine.getSnapshot()
    override fun close() = engine.close()
}
