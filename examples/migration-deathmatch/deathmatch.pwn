// A small Pawn deathmatch, the source of the DarqlineMP port in deathmatch/. See docs/migration/example.md.

#include <a_samp>

#define WIN_KILLS        10
#define KILL_REWARD      500
#define COLOR_INFO       0x33CCFFFF
#define DIALOG_TOP       1

new const Float:gSpawns[][4] = {
    {2495.0, -1687.0, 13.5, 0.0},
    {2470.0, -1660.0, 13.3, 90.0},
    {2520.0, -1660.0, 13.3, 270.0},
    {2480.0, -1665.0, 13.3, 180.0}
};

new const gSkins[] = {105, 106, 107, 270, 271};

new gKills[MAX_PLAYERS];
new gDeaths[MAX_PLAYERS];
new PlayerText:gScoreDraw[MAX_PLAYERS];

forward Advert();

main() {}

public OnGameModeInit()
{
    SetGameModeText("Grove Deathmatch");
    SetWorldTime(12);
    for (new i = 0; i < sizeof(gSkins); i++)
    {
        AddPlayerClass(gSkins[i], gSpawns[0][0], gSpawns[0][1], gSpawns[0][2], gSpawns[0][3], 24, 70, 31, 200, 0, 0);
    }
    CreatePickup(1240, 2, 2480.0, -1675.0, 13.4, -1);
    CreatePickup(1242, 2, 2510.0, -1675.0, 13.4, -1);
    CreateObject(3279, 2496.0, -1648.0, 12.5, 0.0, 0.0, 90.0);
    SetTimer("Advert", 120000, true);
    return 1;
}

public OnPlayerConnect(playerid)
{
    gKills[playerid] = 0;
    gDeaths[playerid] = 0;
    gScoreDraw[playerid] = CreatePlayerTextDraw(playerid, 500.0, 100.0, "Kills: 0");
    PlayerTextDrawShow(playerid, gScoreDraw[playerid]);
    new name[MAX_PLAYER_NAME], text[96];
    GetPlayerName(playerid, name, sizeof(name));
    format(text, sizeof(text), "%s joined the deathmatch.", name);
    SendClientMessageToAll(COLOR_INFO, text);
    SendClientMessage(playerid, COLOR_INFO, "First to 10 kills wins. /kill, /stats and /top.");
    return 1;
}

public OnPlayerRequestClass(playerid, classid)
{
    SetPlayerPos(playerid, gSpawns[0][0], gSpawns[0][1], gSpawns[0][2]);
    return 1;
}

public OnPlayerSpawn(playerid)
{
    new spot = random(sizeof(gSpawns));
    SetPlayerPos(playerid, gSpawns[spot][0], gSpawns[spot][1], gSpawns[spot][2]);
    SetPlayerFacingAngle(playerid, gSpawns[spot][3]);
    SetPlayerHealth(playerid, 100.0);
    SetPlayerArmour(playerid, 50.0);
    ResetPlayerWeapons(playerid);
    GivePlayerWeapon(playerid, 24, 70);
    GivePlayerWeapon(playerid, 31, 200);
    return 1;
}

public OnPlayerDeath(playerid, killerid, reason)
{
    SendDeathMessage(killerid, playerid, reason);
    gDeaths[playerid]++;
    if (killerid == INVALID_PLAYER_ID)
    {
        return 1;
    }
    gKills[killerid]++;
    GivePlayerMoney(killerid, KILL_REWARD);
    SetPlayerScore(killerid, gKills[killerid]);
    new text[32];
    format(text, sizeof(text), "Kills: %d", gKills[killerid]);
    PlayerTextDrawSetString(killerid, gScoreDraw[killerid], text);
    if (gKills[killerid] >= WIN_KILLS)
    {
        new name[MAX_PLAYER_NAME];
        GetPlayerName(killerid, name, sizeof(name));
        format(text, sizeof(text), "%s wins!", name);
        GameTextForAll(text, 5000, 3);
        for (new i = 0; i < MAX_PLAYERS; i++)
        {
            gKills[i] = 0;
            if (IsPlayerConnected(i))
            {
                SetPlayerScore(i, 0);
                PlayerTextDrawSetString(i, gScoreDraw[i], "Kills: 0");
            }
        }
    }
    return 1;
}

public OnPlayerCommandText(playerid, cmdtext[])
{
    if (!strcmp(cmdtext, "/kill", true))
    {
        SetPlayerHealth(playerid, 0.0);
        return 1;
    }
    if (!strcmp(cmdtext, "/stats", true))
    {
        new text[64];
        format(text, sizeof(text), "Kills: %d, deaths: %d", gKills[playerid], gDeaths[playerid]);
        SendClientMessage(playerid, COLOR_INFO, text);
        return 1;
    }
    if (!strcmp(cmdtext, "/top", true))
    {
        new list[512], name[MAX_PLAYER_NAME], line[48];
        for (new i = 0; i < MAX_PLAYERS; i++)
        {
            if (IsPlayerConnected(i))
            {
                GetPlayerName(i, name, sizeof(name));
                format(line, sizeof(line), "%s\t%d\n", name, gKills[i]);
                strcat(list, line);
            }
        }
        ShowPlayerDialog(playerid, DIALOG_TOP, DIALOG_STYLE_LIST, "Kills", list, "Close", "");
        return 1;
    }
    return 0;
}

public Advert()
{
    SendClientMessageToAll(COLOR_INFO, "Type /top to see who is winning.");
}
