"""Production choices after audition. The reference itself never enters the variant pass."""
B=set("""shutdown signin wake cancel select toggle.on toggle.off drop permission
battery.low backup.done focus.on focus.off recovery.ready app.removed
access.on access.off capture suspend""".split())
# Revised manuscripts: K80, duration, scored voices, shared-room send.
EDITS={
'welcome':(-23,3110,'0/PB3/938/-4 146/HF#4/807/-4 321/PA4/907/0 309/VE4/1210/-7 810/PC#5/631/-1 1072/PB4/704/-3 1250/SA3/1476/-8 1390/VA4/1407/-4 1450/PD5/1283/0 1419/CD3/1481/-6',.37),
'notice':(-28,769,'0/HA4/571/0 21/FE4/482/-5 53/VF#4/558/-11',.32),
'message':(-29,649,'0/HF#4/322/-3 116/PA4/407/0 123/HE4/380/-6',.29),
'reminder':(-26,1400,'0/PB4/570/-1 11/HF#4/551/-7 437/PA4/696/0 417/VE4/730/-7 444/HB4/537/-9',.34),
'timer':(-23,1950,'0/PD5/409/0 137/HA4/355/-2 354/PB4/455/-2 849/PD5/455/0 997/HA4/516/-2 1155/VE4/565/-6 1212/FA4/551/-3',.32),
'important':(-25,1170,'0/HA4/292/-4 122/PB4/367/-2 348/PE5/603/0 342/VA4/665/-7 367/HC#5/448/-8',.34),
'urgent':(-22,1650,'0/PA4/266/-1 0/VE4/412/-6 181/PE5/292/0 570/PA4/251/-1 576/VE4/469/-6 761/PE5/297/0 1094/PB4/374/-2 1076/VE4/438/-7',.23),
'security':(-23,1730,'0/ZE4/311/-1 0/CB3/630/-6 164/PB4/348/0 609/KB4/282/-2 790/PB4/311/0 1130/ZE4/394/-1 1117/VB3/460/-6',.21),
'error':(-27,806,'0/FB4/309/-1 174/KA4/253/-2 307/ZE4/283/0 311/KB3/257/-5',.20),
'recovered':(-25,1870,'0/FB4/309/-2 174/KA4/253/-3 307/HE4/601/-2 424/VA4/1119/-6 652/PF#4/886/0 624/CD3/1037/-6 672/HD5/793/-9',.36),
'battery.critical':(-22.5,1740,'0/PB4/306/0 171/PA4/302/-2 355/FE4/337/-1 793/PB4/260/0 932/PA4/249/-1 1092/ZE4/411/-2 1059/CB3/565/-6',.25),
'device.connected':(-28,784,'0/ZD4/315/-3 126/HA4/474/0 136/FF#4/443/-5 116/VD4/504/-8',.30),
'device.disconnected':(-29,682,'0/HA4/299/-1 4/FF#4/272/-6 183/ZD4/316/-2',.21),
'file.failed':(-28,851,'0/XE4/194/-4 127/KB4/205/-1 364/KE4/231/-2 373/ZB3/300/-5',.22),
'install.done':(-27,1460,'0/HD4/384/-3 142/PE4/475/-2 420/PF#4/749/0 434/HA4/691/-5 386/CD3/875/-7',.34),
'access.anchor':(-31,445,'0/FE4/287/0 8/HA4/318/-5 24/XE5/151/-9',.17),
}

# Confusion review. Pair the opening of a lock with a newly voiced release.
REFINE={
'capture':(-33,237,'0/XD5/103/-4 7/KA4/136/0 11/HD4/154/-7',.14),
'wake':(-29,1090,'0/VE4/805/-2 127/HB4/531/-5 250/VA4/661/-6',.37),
'unlock':(-27,930,'0/KA3/302/-4 101/HE4/419/-2 242/PC#5/475/0 236/VA4/556/-6',.34),
'access.on':(-31,715,'0/KD4/268/-3 165/HD5/365/-1 167/FA4/417/-5',.25),
'network.disconnected':(-30,715,'0/HE4/277/-4 5/HB4/292/-1 218/XA4/173/-3 314/KE4/213/-4',.22),
'denied':(-27,727,'0/ZE4/205/-1 5/KB4/162/-3 235/ZE4/246/0 241/KB3/262/-5 236/XB4/172/-5',.19),
}

# The interrupted timer revealed an ambiguous continuation. Contrast bow and pluck.
POWER=('battery.critical',-22.5,1740,.25)
POWER_STUDY='0/ZE4/235/-1 0/CB3/440/-5 94/PA4/276/0 262/FE4/314/-2 663/ZE4/236/0 760/PA4/276/-1 927/PE4/331/-1 1192/FB3/399/-2 1164/CE3/458/-5'
REFINE['battery.critical']=(-22.5,1740,'0/VB4/319/-2 12/ZE4/316/-2 166/PA4/338/0 418/FE4/318/-1 761/VB4/299/-2 767/ZE4/280/-3 918/PA4/308/0 1143/FE4/414/-1 1099/CB3/510/-5',.25)

# Edition 1.2.0 preserves the original study bank and changes only the nine release takes.
REFINE.update({
    'confirm': (-30.0, 315, '0/FE4/224/-1 44/XB4/160/-4', 0.2),
    'drop': (-32.0, 246, '0/XB4/117/-3 46/KF#3/134/-1', 0.15),
    'unavailable': (-30.0, 352, '0/KC#5/154/-3 121/XF#4/152/-1 124/KB3/118/-6', 0.14),
    'notice': (-28, 769, '0/VB3/602/-5 42/HD5/461/-2 61/FF#4/462/-4', 0.33),
    'recovered': (-25, 1870, '0/FB4/284/-1 174/KA4/433/-3 383/VE4/744/-4 681/CF#3/947/-5 705/PD5/806/-1 728/HA4/672/-5', 0.32),
    'network.connected': (-30.0, 740, '0/ZF#3/305/-3 130/HE4/414/-2 205/HC#5/344/-1 209/VB4/335/-6', 0.26),
    'battery.critical': (-22.5, 1740, '0/PB4/252/-2 12/VF#4/341/-5 152/KA4/243/-2 358/ZD4/229/-1 762/KB4/267/-2 778/VF#4/352/-4 916/FA4/272/-2 1132/ZB3/343/-1 1148/CE3/422/-5', 0.2),
    'access.anchor': (-31, 445, '0/KB3/278/-2 21/HF#4/255/-4 45/VE4/289/-5', 0.18),
    'access.off': (-31.0, 534, '0/KD5/195/-5 104/FB3/310/-2 116/VF#4/301/-3', 0.17),
})

# Edition 1.3.0 preserves the original study bank and changes only thirteen additional release takes.
REFINE.update({
    'lock': (-28.0, 473, '0/VE4/359/-5 46/KC#5/141/-2 163/ZB3/207/-2', 0.16),
    'unlock': (-27, 930, '0/FE4/443/-2 146/KB3/265/-2 361/VD5/401/-4 378/HF#4/351/-2', 0.31),
    'drop': (-32.0, 246, '0/XB4/101/-5 35/ZF#3/144/-2 48/FE4/119/-5', 0.1),
    'important': (-25, 1170, '0/PD5/385/-1 18/VA4/691/-5 185/XF#4/231/-3 403/HB4/513/-2 431/FE4/478/-5', 0.3),
    'device.connected': (-28, 784, '0/FB4/359/-3 15/VD4/524/-4 209/HE5/296/-3 231/KF#4/277/-2', 0.25),
    'device.disconnected': (-29, 682, '0/KE5/196/-4 31/FF#4/200/-2 196/VD4/264/-4 229/KB4/208/-3', 0.17),
    'network.connected': (-30.0, 740, '0/FE4/363/-3 26/VC#5/415/-5 201/HA3/304/-2 228/KB4/219/-4', 0.22),
    'charge.started': (-31.0, 814, '0/VB3/602/-5 5/KF#4/321/-4 195/FE4/404/-2 213/HC#5/285/-5', 0.28),
    'charge.stopped': (-31.0, 572, '0/KE4/231/-2 12/XD5/146/-6 36/VC#5/275/-7 169/ZA3/236/-3', 0.17),
    'recovery.ready': (-27.0, 1140, '0/FE4/463/-2 180/HD5/430/-1 427/KB4/313/-3 446/VF#4/466/-4', 0.3),
    'access.anchor': (-31, 445, '0/FC#5/275/-4 20/VA3/281/-7 49/KE4/186/-2', 0.17),
    'access.on': (-31, 715, '0/FC#5/370/-2 161/VE4/430/-4 218/HB4/329/-3', 0.23),
    'access.off': (-31.0, 534, '0/XB4/161/-2 19/VE4/242/-4 177/FC#4/236/-2', 0.14),
})
