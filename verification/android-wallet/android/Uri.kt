package android.net

import java.net.URI

// A JVM double for the hierarchical URIs in these cases. The SDK jar is used
// separately to check the production source against the real Android API.
class Uri private constructor(private val value: URI) {
    val isHierarchical = !value.isOpaque
    val scheme: String? = value.scheme
    val authority: String? = value.authority
    val encodedAuthority: String? = value.rawAuthority
    val host: String? = value.host
    val fragment: String? = value.fragment
    val path: String? = value.path
    private val query = value.query.orEmpty().split('&')
        .map { it.substringBefore('=') to it.substringAfter('=', "") }
    val queryParameterNames = query.map { it.first }.toSet()

    fun getQueryParameters(field: String) = query.filter { it.first == field }.map { it.second }

    fun getQueryParameter(field: String) = getQueryParameters(field).firstOrNull()

    override fun toString() = value.toString()

    companion object {
        fun parse(value: String) = Uri(URI(value))
    }
}
