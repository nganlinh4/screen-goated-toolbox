package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AccessibilityPointerCheckpointTest {
    @Test
    fun tapOnDismissCapableRowAndInertContentProceedWithoutConfirmation() {
        val captured = observation(listOf(ROW, TITLE, REPLY))
        val lease = requireNotNull(captured.surfaceLease(DISPLAY, WINDOW_ID))

        assertNull(tap(captured, lease, x = 30f, y = 20f))
        assertNull(tap(captured, lease, x = 170f, y = 20f))
    }

    @Test
    fun truncatedCaptureAllowsUnplacedTapWithinLeasedRoutineSurface() {
        val truncated = observation(listOf(ROW), truncated = true)
        val routineOnly = observation(listOf(REPLY), truncated = true)

        assertNull(tap(truncated, requireNotNull(truncated.surfaceLease(DISPLAY, WINDOW_ID)), 100f, 300f))
        assertNull(tap(routineOnly, requireNotNull(routineOnly.surfaceLease(DISPLAY, WINDOW_ID)), 100f, 300f))
    }

    @Test
    fun dragAcrossDismissCapableRowProceedsWhileControllerOverlayAndOsStepStayBlocked() {
        val captured = observation(listOf(ROW, TITLE, REPLY))
        val lease = requireNotNull(captured.surfaceLease(DISPLAY, WINDOW_ID))

        assertNull(
            validateSurfaceMutationLease(
                captured,
                GENERATION,
                lease,
                affectedBounds = TargetBounds(30, 20, 170, 20),
            ),
        )

        val overlayObservation = observation(
            listOf(ROW),
            controllerOwned = true,
        )
        val overlayLease = requireNotNull(overlayObservation.surfaceLease(DISPLAY, WINDOW_ID))
        assertEquals(
            "controller_surface_blocked",
            tap(overlayObservation, overlayLease, 30f, 20f)?.code,
        )

        val osStepObservation = observation(
            listOf(ROW),
            targetAuthority = AccessibilityTargetAuthority.OS_OWNED_USER_STEP,
        )
        val osStepLease = requireNotNull(osStepObservation.surfaceLease(DISPLAY, WINDOW_ID))
        assertEquals(
            "os_owned_confirmation",
            tap(osStepObservation, osStepLease, 30f, 20f)?.code,
        )
    }

    private fun tap(
        captured: AccessibilityObservation,
        lease: AccessibilitySurfaceLease,
        x: Float,
        y: Float,
    ) = validateSurfaceMutationLease(
        captured,
        GENERATION,
        lease,
        affectedBounds = TargetBounds(x.toInt(), y.toInt(), x.toInt() + 1, y.toInt() + 1),
    )

    private fun observation(
        elements: List<AccessibilityElement>,
        truncated: Boolean = false,
        controllerOwned: Boolean = false,
        targetAuthority: AccessibilityTargetAuthority = AccessibilityTargetAuthority.ROUTINE,
    ) = AccessibilityObservation(
        generation = GENERATION,
        observedAtMs = 1,
        displayRotation = 0,
        densityDpi = 320,
        windows = listOf(
            AccessibilityWindowSnapshot(
                id = WINDOW_ID.toInt(),
                displayId = DISPLAY,
                layer = 1,
                type = "application",
                title = null,
                packageName = PACKAGE,
                active = true,
                focused = true,
                bounds = SURFACE_BOUNDS,
                controllerOwned = controllerOwned,
                targetAuthority = targetAuthority,
            ),
        ),
        elements = elements,
        truncated = truncated,
    )

    private companion object {
        const val GENERATION = 12L
        const val DISPLAY = 0
        const val WINDOW_ID = 4L
        const val PACKAGE = "fixture.app"
        val SURFACE_BOUNDS = TargetBounds(0, 0, 200, 400)

        fun element(
            id: Int,
            node: String,
            bounds: TargetBounds,
            actions: Set<String>,
            label: String,
        ) = AccessibilityElement(
            id = id,
            role = "button",
            label = label,
            value = null,
            hint = null,
            stateDescription = null,
            viewId = null,
            packageName = PACKAGE,
            className = null,
            bounds = bounds,
            actions = actions,
            enabled = true,
            visible = true,
            focused = false,
            selected = false,
            checked = null,
            controllerOwned = false,
            target = PhoneControlTargetIdentity(
                snapshotGeneration = GENERATION,
                displayId = DISPLAY,
                windowId = WINDOW_ID,
                packageOrSurface = PACKAGE,
                nodeOrDocumentIdentity = node,
                bounds = bounds,
                observationTimestampMs = 1,
            ),
            targetAuthority = AccessibilityTargetAuthority.ROUTINE,
        )

        val ROW = element(
            1,
            "4:0.1:fixture:id/row",
            TargetBounds(0, 0, 200, 60),
            setOf("click", "dismiss"),
            "Order #12",
        )
        val TITLE = element(
            2,
            "4:0.1.0",
            TargetBounds(10, 10, 120, 40),
            emptySet(),
            "Order #12 shipped",
        )
        val REPLY = element(
            3,
            "4:0.1.1:fixture:id/reply",
            TargetBounds(150, 10, 195, 40),
            setOf("click"),
            "Reply",
        )
    }
}
