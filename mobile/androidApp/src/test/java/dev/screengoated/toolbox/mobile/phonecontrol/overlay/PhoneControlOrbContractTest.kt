package dev.screengoated.toolbox.mobile.phonecontrol.overlay

import dev.screengoated.toolbox.mobile.service.overlay.NO_TAP_TINT_CSS
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.double
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneControlOrbContractTest {
    @Test
    fun dragDismissUsesTheSharedSingleTargetContract() {
        val fixture = Json.parseToJsonElement(fixtureFile().readText()).jsonObject
        val invariants = fixture.getValue("invariants").jsonObject

        assertEquals("shared_android_dismiss_bubble", invariants.string("dragDismissOwner"))
        assertEquals("single_bottom_target", invariants.string("dragDismissTargets"))
        assertEquals("stop_phone_control_service", invariants.string("dragDismissCommit"))
        assertEquals("hide_target_and_keep_session", invariants.string("dragDismissCancel"))
        assertEquals("current_raw_pointer", invariants.string("dragDismissCoordinates"))
    }

    @Test
    fun audioReactionMatchesTheCanonicalWindowsPcmMapping() {
        val fixture = Json.parseToJsonElement(fixtureFile().readText()).jsonObject
        val audio = fixture.getValue("invariants").jsonObject
            .getValue("audioReaction").jsonObject

        assertEquals(120.0 / 32768.0, audio.getValue("voicedThreshold").jsonPrimitive.double, 0.0)
        assertEquals(32768.0 / 4000.0, audio.getValue("gain").jsonPrimitive.double, 0.0)
        assertEquals(80L, audio.getValue("updateIntervalMs").jsonPrimitive.long)
    }

    @Test
    fun captureAndTouchRegionsRemainSeparateAcrossPlatforms() {
        val fixture = Json.parseToJsonElement(fixtureFile().readText()).jsonObject
        val invariants = fixture.getValue("invariants").jsonObject

        assertEquals("canonical_renderer_orb_region", invariants.string("captureRegionOwner"))
        assertEquals("orb_glow_and_caption", invariants.string("captureRegionIncludes"))
        assertEquals("orb_touch_shim_only", invariants.string("interactionRegion"))
        assertTrue(invariants.getValue("captionGrowthDoesNotExpandTouchSurface").jsonPrimitive.boolean)
        assertEquals("default_physical_display", invariants.string("androidVisualDisplay"))
        assertTrue(
            invariants.getValue("allPointerProvidersRelocateBeforeIntersectingDispatch")
                .jsonPrimitive.boolean,
        )
    }

    @Test
    fun productFontIsReadyBeforeTheCanonicalRendererBecomesVisible() {
        val fixture = Json.parseToJsonElement(fixtureFile().readText()).jsonObject
        val invariants = fixture.getValue("invariants").jsonObject

        assertEquals("Google Sans Flex", invariants.string("captionFont"))
        assertTrue(invariants.getValue("captionFontReadyBeforeVisible").jsonPrimitive.boolean)
        assertEquals("shared_product_font", invariants.string("captionFontPayloadOwner"))
        assertTrue(PHONE_CONTROL_ORB_RENDERER_CSS.contains("@font-face"))
        assertTrue(PHONE_CONTROL_ORB_RENDERER_CSS.contains(NO_TAP_TINT_CSS))
        assertTrue(PHONE_CONTROL_ORB_RENDERER_CSS.contains(PHONE_CONTROL_ORB_FONT_URL))
        assertTrue(isPhoneControlOrbFontRequest(PHONE_CONTROL_ORB_FONT_URL, "GET"))
        assertTrue(!isPhoneControlOrbFontRequest("$PHONE_CONTROL_ORB_FONT_URL?stale=1", "GET"))
        assertTrue(!isPhoneControlOrbFontRequest(PHONE_CONTROL_ORB_FONT_URL, "POST"))
        assertTrue(
            !isPhoneControlOrbFontRequest(
                "file:///sdcard/GoogleSansFlex.woff",
                "GET",
            ),
        )
    }

    private fun fixtureFile(): File {
        val workingDirectory = requireNotNull(System.getProperty("user.dir"))
        return generateSequence(File(workingDirectory).absoluteFile) { current ->
            current.parentFile ?: return@generateSequence null
        }.map { root -> File(root, FIXTURE_PATH) }
            .firstOrNull(File::isFile)
            ?: error("Could not locate $FIXTURE_PATH from $workingDirectory")
    }

    private fun kotlinx.serialization.json.JsonObject.string(field: String): String =
        getValue(field).jsonPrimitive.content

    private companion object {
        const val FIXTURE_PATH = "parity-fixtures/phone-control/orb-contract.json"
    }
}
