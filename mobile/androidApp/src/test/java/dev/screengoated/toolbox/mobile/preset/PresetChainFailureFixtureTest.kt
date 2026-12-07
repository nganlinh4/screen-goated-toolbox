package dev.screengoated.toolbox.mobile.preset

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

/** Replays the shared retry-policy cases the Windows `failure_policy.rs` tests also read. */
class PresetChainFailureFixtureTest {
    @Test
    fun failurePolicyMatchesSharedFixture() {
        val fixture = Json.parseToJsonElement(fixtureFile().readText()).jsonObject
        val cases = fixture.getValue("retry_circuit").jsonObject.getValue("failure_policy_cases").jsonArray
        for (item in cases) {
            val case = item.jsonObject
            val error = case.getValue("error").jsonPrimitive.content
            val failure = PresetChainFailure.of(error)
            assertEquals(error, case.getValue("advances_chain").jsonPrimitive.boolean, failure.advancesChain)
            assertEquals(error, case.getValue("blocks_provider").jsonPrimitive.boolean, failure.blocksProvider)
            assertEquals(
                error,
                case.getValue("cooldown").jsonPrimitive.content,
                failure.cooldown()?.name?.lowercase().orEmpty(),
            )
        }
    }

    private fun fixtureFile(): File {
        var directory: File? = File(requireNotNull(System.getProperty("user.dir"))).absoluteFile
        while (directory != null) {
            val candidate = File(directory, "parity-fixtures/preset-system/retry-runtime.json")
            if (candidate.isFile) return candidate
            directory = directory.parentFile
        }
        error("Could not locate the retry-runtime fixture.")
    }
}
