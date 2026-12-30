import { createRoot } from 'react-dom/client';
import { Example } from './src/example';
import './src/style.css';

createRoot(document.getElementById('mount')!).render(<Example />);
