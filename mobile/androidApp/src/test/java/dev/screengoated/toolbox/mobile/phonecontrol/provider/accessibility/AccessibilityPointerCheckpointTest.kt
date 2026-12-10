package dev.screengoated.toolbox.mobile.phonecontrol.provider.accessibility

import dev.screengoated.toolbox.mobile.phonecontrol.result.PhoneControlTargetIdentity
import dev.screengoated.toolbox.mobile.phonecontrol.result.TargetBounds
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AccessibilityPointerCheckpointTest {
    @Test
    fun tapOnInertContentReachesTheClickableConsequentialRowAndRefuses() {
        val captured = observation(listOf(ROW, TITLE, REPLY))
        val lease = requireNotNull(captured.surfaceLease(DISPLAY, WINDOW_ID))

        val failure = tap(captured, lease, x = 30f, y = 20f)

        assertEquals(CONSEQUENTIAL_CONFIRMATION_REQUIRED, failure?.code)
        assertEquals("4:0.1:fixture:id/row", failure?.consequentialTarget?.nodeIdentity)
        assertEquals(PLATFORM_DISMISS_RISK, failure?.consequentialTarget?.risk)
        assertEquals("Order #12", failure?.consequentialTarget?.label)
    }

    @Test
    fun tapOnARoutineClickableChildIsAllowedAndPointersNeverConfirm() {
        val captured = observation(listOf(ROW, TITLE, REPLY))
        val lease = requireNotNull(captured.surfaceLease(DISPLAY, WINDOW_ID))

        assertNull(tap(captured, lease, x = 170f, y = 20f))
        assertEquals(
            CONSEQUENTIAL_CONFIRMATION_REQUIRED,
            validateSurfaceMutationLease(
                captured,
                GENERATION,
                lease,
                AccessibilityMutationKind.POINTER_ACTIVATE,
                confirmed = true,
                affectedBounds = TargetBounds(30, 20, 31, 21),
                activations = listOf(PointerActivation(30f, 20f)),
            )?.code,
        )
    }

    @Test
    fun semanticRoutesAreNotHitTested() {
        val captured = observation(listOf(ROW, TITLE, REPLY))
        val lease = requireNotNull(captured.surfaceLease(DISPLAY, WINDOW_ID))

        assertNull(
            validateSurfaceMutationLease(
                captured,
                GENERATION,
                lease,
                AccessibilityMutationKind.POINTER_ACTIVATE,
                confirmed = false,
                affectedBounds = TargetBounds(30, 20, 31, 21),
            ),
        )
    }

    @Test
    fun truncatedCaptureRefusesAnUnplacedTapOnlyBesideAConsequentialControl() {
        val truncated = observation(listOf(ROW), truncated = true)
        val routineOnly = observation(listOf(REPLY), truncated = true)

        assertEquals(
            CONSEQUENTIAL_POINTER_UNPLACED,
            tap(truncated, requireNotNull(truncated.surfaceLease(DISPLAY, WINDOW_ID)), 100f, 300f)?.code,
        )
        assertNull(tap(routineOnly, requireNotNull(routineOnly.surfaceLease(DISPLAY, WINDOW_ID)), 100f, 300f))
    }

    @Test
    fun dragRefusesWhenEitherEndpointHitsAConsequentialControlButScrollDoesNot() {
        val captured = observation(listOf(ROW, TITLE, REPLY))
        val lease = requireNotNull(captured.surfaceLease(DISPLAY, WINDOW_ID))

        val fromRisky = validateSurfaceMutationLease(
            captured,
            GENERATION,
            lease,
            AccessibilityMutationKind.POINTER_ACTIVATE,
            confirmed = false,
            affectedBounds = TargetBounds(30, 20, 170, 20),
            activations = dragPointerActivations(AccessibilityMutationKind.POINTER_ACTIVATE, 30f, 20f, 170f, 20f),
        )
        val toRisky = validateSurfaceMutationLease(
            captured,
            GENERATION,
            lease,
            AccessibilityMutationKind.POINTER_ACTIVATE,
            confirmed = false,
            affectedBounds = TargetBounds(30, 20, 170, 20),
            activations = dragPointerActivations(AccessibilityMutationKind.POINTER_ACTIVATE, 170f, 20f, 30f, 20f),
        )
        val bothRoutine = validateSurfaceMutationLease(
            captured,
            GENERATION,
            lease,
            AccessibilityMutationKind.POINTER_ACTIVATE,
            confirmed = false,
            affectedBounds = TargetBounds(160, 20, 180, 30),
            activations = dragPointerActivations(AccessibilityMutationKind.POINTER_ACTIVATE, 160f, 20f, 180f, 30f),
        )
        val scrollOverRisky = validateSurfaceMutationLease(
            captured,
            GENERATION,
            lease,
            AccessibilityMutationKind.NAVIGATION_GESTURE,
            confirmed = false,
            affectedBounds = TargetBounds(30, 20, 170, 20),
            activations = dragPointerActivations(AccessibilityMutationKind.NAVIGATION_GESTURE, 30f, 20f, 170f, 20f),
        )

        assertEquals(CONSEQUENTIAL_CONFIRMATION_REQUIRED, fromRisky?.code)
        assertEquals(CONSEQUENTIAL_CONFIRMATION_REQUIRED, toRisky?.code)
        assertNull(bothRoutine)
        assertNull(scrollOverRisky)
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
        AccessibilityMutationKind.POINTER_ACTIVATE,
        confirmed = false,
        affectedBounds = TargetBounds(x.toInt(), y.toInt(), x.toInt() + 1, y.toInt() + 1),
        activations = listOf(PointerActivation(x, y)),
    )

    private fun observation(
        elements: List<AccessibilityElement>,
        truncated: Boolean = false,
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
                controllerOwned = false,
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
            authority: AccessibilityTargetAuthority,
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
            targetAuthority = authority,
        )

        val ROW = element(
            1,
            "4:0.1:fixture:id/row",
            TargetBounds(0, 0, 200, 60),
            setOf("click", "dismiss"),
            AccessibilityTargetAuthority.CONSEQUENTIAL,
            "Order #12",
        )
        val TITLE = element(
            2,
            "4:0.1.0",
            TargetBounds(10, 10, 120, 40),
            emptySet(),
            AccessibilityTargetAuthority.ROUTINE,
            "Order #12 shipped",
        )
        val REPLY = element(
            3,
            "4:0.1.1:fixture:id/reply",
            TargetBounds(150, 10, 195, 40),
            setOf("click"),
            AccessibilityTargetAuthority.ROUTINE,
            "Reply",
        )
    }
}
