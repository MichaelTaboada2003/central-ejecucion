import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { StopExternalModal } from '../StopExternalModal'
import { proyecto } from '../../../test/fixtures'

vi.mock('../../../api', () => ({
  api: { listExternalServers: async () => [{ port: 5177, pid: 1765, command: 'node' }, { port: 8004, pid: 71682, command: 'Python' }] },
}))

it('enseña todo lo que se va a cerrar y solo actúa al confirmar', async () => {
  const onConfirm = vi.fn()
  render(<StopExternalModal project={proyecto({ name: 'lab' })} restart={false} busy={false} onClose={vi.fn()} onConfirm={onConfirm} />)
  expect(await screen.findByText(':5177')).toBeTruthy()
  expect(screen.getByText(':8004')).toBeTruthy()
  expect(onConfirm).not.toHaveBeenCalled()
  await userEvent.click(screen.getByRole('button', { name: 'Detener' }))
  expect(onConfirm).toHaveBeenCalledOnce()
})
