package id.alignment.gray.wire

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull

val json = Json { ignoreUnknownKeys = true; explicitNulls = false; prettyPrint = false }

fun JsonObject.text(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull
fun JsonObject.long(key: String): Long? = (this[key] as? JsonPrimitive)?.longOrNull
fun JsonObject.number(key: String): Double? = (this[key] as? JsonPrimitive)?.doubleOrNull
fun JsonObject.yes(key: String): Boolean = (this[key] as? JsonPrimitive)?.booleanOrNull == true
fun JsonObject.obj(key: String): JsonObject? = this[key] as? JsonObject
fun JsonObject.list(key: String): List<JsonElement> = (this[key] as? JsonArray).orEmpty()
fun JsonObject.objects(key: String): List<JsonObject> = list(key).filterIsInstance<JsonObject>()
fun JsonObject.texts(key: String): List<String> = list(key).mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
fun JsonObject.with(vararg more: Pair<String, JsonElement?>): JsonObject =
    JsonObject(this + more.mapNotNull { (key, value) -> value?.let { key to it } })

fun row(build: JsonObjectBuilder.() -> Unit): JsonObject = kotlinx.serialization.json.buildJsonObject(build)
