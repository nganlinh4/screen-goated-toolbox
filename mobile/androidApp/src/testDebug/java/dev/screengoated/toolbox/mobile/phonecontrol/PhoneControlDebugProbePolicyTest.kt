package dev.screengoated.toolbox.mobile.phonecontrol

import dev.screengoated.toolbox.mobile.phonecontrol.tools.PhoneControlToolRegistry
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneControlDebugProbePolicyTest {
    @Test
    fun hostExecutionDeadlineIsStructurallyBoundedOnDevice() {
        assertEquals(
            MIN_DEBUG_PROBE_EXECUTION_TIMEOUT_MS,
            boundedDebugProbeExecutionTimeoutMs(Long.MIN_VALUE),
        )
        assertEquals(
            DEFAULT_DEBUG_PROBE_EXECUTION_TIMEOUT_MS,
            boundedDebugProbeExecutionTimeoutMs(DEFAULT_DEBUG_PROBE_EXECUTION_TIMEOUT_MS),
        )
        assertEquals(
            MAX_DEBUG_PROBE_EXECUTION_TIMEOUT_MS,
            boundedDebugProbeExecutionTimeoutMs(Long.MAX_VALUE),
        )
    }

    @Test
    fun mutationAcknowledgementComesOnlyFromTheExactRegistryHandlerContract() {
        PhoneControlToolRegistry.specs.forEach { spec ->
            assertEquals(
                "unexpected unacknowledged decision for ${spec.name}",
                !spec.requiresMutationAcknowledgement,
                debugProbeAllows(spec.name, mutationAcknowledged = false),
            )
            assertTrue(debugProbeAllows(spec.name, mutationAcknowledged = true))
        }
    }

    @Test
    fun unknownFutureNamesRemainDispatchableToTheTypedUnknownToolBoundary() {
        assertTrue(debugProbeAllows("future_provider_tool", mutationAcknowledged = false))
    }

    @Test
    fun admissionKeepsOneJobOwnedUntilThatExactLeaseSettles() {
        val admission = DebugProbeAdmission()
        val cancellations = AtomicInteger()
        val firstOperation = DebugProbeOperation("first").apply {
            attachCancellation { cancellations.incrementAndGet() }
        }
        val secondOperation = DebugProbeOperation("second")
        val first = requireNotNull(admission.tryAdmit("first", firstOperation))

        assertEquals(null, admission.tryAdmit("second", secondOperation))
        admission.cancel("first")
        assertEquals(1, cancellations.get())
        assertEquals(null, admission.tryAdmit("second", secondOperation))

        admission.release(DebugProbeLease("first", DebugProbeOperation("first")))
        assertEquals(null, admission.tryAdmit("second", secondOperation))
        admission.release(first)
        assertTrue(admission.tryAdmit("second", secondOperation) != null)
    }

    @Test
    fun cancellationBeforeToolJobAttachIsDeliveredExactlyOnceAfterAttach() {
        val operation = DebugProbeOperation("cancel-before-attach")
        val cancellations = AtomicInteger()

        operation.requestCancellation(suppressFutureReceipt = true)
        assertEquals(0, cancellations.get())
        operation.attachCancellation { cancellations.incrementAndGet() }
        operation.requestCancellation(suppressFutureReceipt = true)

        assertEquals(1, cancellations.get())
    }

    @Test
    fun cancelledOperationCannotPublishALateReceipt() {
        val operation = DebugProbeOperation("no-resurrection")
        var published = false

        operation.requestCancellation(suppressFutureReceipt = true)

        assertFalse(operation.publishReceiptIfAllowed { published = true })
        assertFalse(published)
    }

    @Test
    fun dispatcherStorePreservesStatefulProvidersForTheDebugProcessLifetime() {
        val creations = AtomicInteger()
        val store = DebugProbeDispatcherStore<Any>()

        val first = store.getOrCreate {
            creations.incrementAndGet()
            Any()
        }
        val second = store.getOrCreate {
            creations.incrementAndGet()
            Any()
        }

        assertTrue(first === second)
        assertEquals(1, creations.get())
    }
}
