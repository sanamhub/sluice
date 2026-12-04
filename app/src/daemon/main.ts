import '../lib/tokens.css'
import { mount } from 'svelte'
import Daemon from './Daemon.svelte'

mount(Daemon, { target: document.getElementById('app')! })
