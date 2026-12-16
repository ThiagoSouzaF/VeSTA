import { api } from '../../lib/api';
// Calls of the file methods. Errors stay inside the panel (no toast): the message is cleaned of Electron's prefix.
export async function filesCall(method, args) {
  if (!api) throw new Error('Abra o VeSTA pelo aplicativo desktop.');
  try {
    return await api.call(method, args);
  } catch (e) {
    throw new Error(String(e.message).replace(/^Error invoking remote method '[^']+': (\w*Error: )?/, ''));
  }
}
